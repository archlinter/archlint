use crate::api::options::ScanOptions;
use crate::api::result::{IncrementalResult, ScanResult, SmellWithExplanation};
use crate::args::ScanArgs;
use crate::config::Config;
use crate::detectors::DetectorRegistry;
use crate::engine::context::AnalysisContext;
use crate::engine::AnalysisEngine;
use crate::error::Result;
use crate::incremental::IncrementalState;
use crate::parser::{FileIgnoredLines, ImportParser, ParserConfig};
use crate::resolver::PathResolver;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

fn compute_config_hash(config: &Config) -> Result<String> {
    let serialized = serde_json::to_string(config)?;
    let mut hasher = Sha256::new();
    hasher.update(serialized.as_bytes());
    Ok(format!("{:x}", hasher.finalize()))
}

/// High-level analyzer for incremental project analysis.
///
/// The `Analyzer` maintains an internal state of the project, allowing for fast
/// incremental scans when files change. It tracks dependencies, symbols, and metrics
/// to only re-run necessary detectors.
pub struct Analyzer {
    state: IncrementalState,
    args: ScanArgs,
    config: Config,
    project_root: PathBuf,
}

impl Analyzer {
    /// Create a new analyzer for the given project path.
    ///
    /// This will perform initial configuration discovery and project root detection.
    pub fn new<P: AsRef<Path>>(path: P, options: ScanOptions) -> Result<Self> {
        let path_ref = path.as_ref();
        let config = match (options.config.clone(), options.config_path.as_ref()) {
            (Some(cfg), _) => cfg,
            (None, Some(p)) => Config::load(p)?,
            (None, None) => Config::load_or_default(None, Some(path_ref))?,
        };

        let project_root = crate::project_root::detect_project_root(path_ref);
        let args = options.to_scan_args(path_ref);
        let config_hash = compute_config_hash(&config)?;

        Ok(Self {
            state: IncrementalState::new(project_root.clone(), config_hash),
            args,
            config,
            project_root,
        })
    }

    /// Perform a full scan of the project.
    ///
    /// This should be called at least once to initialize the analyzer state.
    pub fn scan(&mut self) -> Result<ScanResult> {
        let engine = AnalysisEngine::new(self.args.clone(), self.config.clone())?;
        let report = engine.run()?;

        // Initialize state from report
        self.state.graph = Arc::new(report.graph.clone().unwrap_or_default());
        self.state.file_symbols = Arc::new(report.file_symbols.clone());
        self.state.file_metrics = Arc::new(report.file_metrics.clone());
        self.state.function_complexity = Arc::new(report.function_complexity.clone());
        self.state.ignored_lines = Arc::new(report.ignored_lines.clone());
        self.state.churn_map = report.churn_map.clone();
        self.state.presets = report.presets.clone();
        self.state.last_full_scan = Some(Instant::now());

        // Update framework and project info from engine/context if possible
        let detected_frameworks =
            crate::framework::detector::FrameworkDetector::detect(&self.project_root);
        let pkg_config = crate::package_json::PackageJsonParser::parse(&self.project_root)?;

        self.state.detected_frameworks = detected_frameworks;
        self.state.script_entry_points = pkg_config.entry_points;
        self.state.dynamic_load_patterns = pkg_config.dynamic_load_patterns;
        self.state.package_json_dirs = pkg_config.package_json_dirs;

        // Synchronize config hash
        self.state.config_hash = compute_config_hash(&self.config)?;

        // Build reverse deps
        self.state.reverse_deps.clear();
        for (from, to) in self.state.graph.edges() {
            if let (Some(from_path), Some(to_path)) = (
                self.state.graph.get_file_path(from),
                self.state.graph.get_file_path(to),
            ) {
                self.state
                    .reverse_deps
                    .entry(to_path.clone())
                    .or_default()
                    .insert(from_path.clone());
            }
        }

        let files = crate::api::build_file_info(&report, &self.project_root)?;
        Ok(ScanResult::from_report(
            report,
            files,
            &self.project_root,
            &self.config.scoring,
        ))
    }

    /// Perform an incremental scan for the changed files.
    ///
    /// This will automatically detect affected files based on the dependency graph
    /// and only re-run detectors for those files.
    pub fn scan_incremental(&mut self, changed: Vec<PathBuf>) -> Result<IncrementalResult> {
        self.scan_incremental_inner(changed, None)
    }

    /// Check if config changed and perform full rescan if needed
    fn check_config_and_full_rescan(
        &mut self,
        start: &Instant,
    ) -> Result<Option<IncrementalResult>> {
        let current_hash = compute_config_hash(&self.config)?;
        if current_hash == self.state.config_hash {
            return Ok(None);
        }

        log::info!("Config changed, triggering full rescan");
        let result = self.scan()?;
        Ok(Some(IncrementalResult {
            smells: result.smells,
            affected_files: result.files.iter().map(|f| f.path.clone()).collect(),
            changed_count: result.summary.files_analyzed,
            affected_count: result.summary.files_analyzed,
            analysis_time_ms: start.elapsed().as_millis() as u64,
        }))
    }

    /// Create analysis context from current state
    fn create_analysis_context(&self) -> AnalysisContext {
        AnalysisContext {
            ignored: crate::path_matcher::PathMatcher::from_config(
                &self.config,
                &self.project_root,
            ),
            project_path: self.project_root.clone(),
            graph: Arc::clone(&self.state.graph),
            file_symbols: Arc::clone(&self.state.file_symbols),
            function_complexity: Arc::clone(&self.state.function_complexity),
            file_metrics: Arc::clone(&self.state.file_metrics),
            ignored_lines: Arc::clone(&self.state.ignored_lines),
            churn_map: self.state.churn_map.clone(),
            config: self.config.clone(),
            script_entry_points: self.state.script_entry_points.clone(),
            dynamic_load_patterns: self.state.dynamic_load_patterns.clone(),
            detected_frameworks: self.state.detected_frameworks.clone(),
            presets: self.state.presets.clone(),
            package_json_dirs: self.state.package_json_dirs.clone(),
        }
    }

    fn cache_file_local_smells(
        &mut self,
        detector_id: &str,
        smells: &[crate::detectors::ArchSmell],
    ) {
        for smell in smells {
            for file in &smell.files {
                let cache_key = (detector_id.to_string(), file.clone());
                self.state
                    .file_local_cache
                    .entry(cache_key)
                    .or_default()
                    .push(smell.clone());
            }
        }
    }

    /// Run detectors and filter results to affected files
    fn run_detectors_incremental(
        &mut self,
        enabled_detectors: &[(String, Box<dyn crate::detectors::Detector>)],
        registry: &DetectorRegistry,
        ctx: &AnalysisContext,
        affected: &HashSet<PathBuf>,
        cache_file_local: bool,
    ) -> Vec<SmellWithExplanation> {
        let mut all_smells = Vec::new();

        for (detector_id, detector) in enabled_detectors {
            let info = registry.get_info(detector_id);
            let is_file_local =
                info.is_some_and(|i| i.category == crate::detectors::DetectorCategory::FileLocal);

            let smells = detector.detect(ctx);

            // Cache FileLocal results if requested
            if cache_file_local && is_file_local {
                self.cache_file_local_smells(detector_id, &smells);
            }

            // Filter to affected files
            for smell in smells {
                if smell.files.iter().any(|f| affected.contains(f)) {
                    let explanation = crate::explain::ExplainEngine::explain(&smell, &ctx.config);
                    all_smells.push(SmellWithExplanation { smell, explanation });
                }
            }
        }

        all_smells
    }

    /// Perform an incremental scan using file content overlays.
    ///
    /// This is useful for IDEs where files might be changed in-memory but not yet
    /// saved to disk. The `overlays` map should contain the file path and its
    /// current content.
    pub fn scan_incremental_with_overlays(
        &mut self,
        changed: Vec<PathBuf>,
        overlays: HashMap<PathBuf, String>,
    ) -> Result<IncrementalResult> {
        self.scan_incremental_inner(changed, Some(overlays))
    }

    fn get_active_parser_config(
        &self,
        enabled_detectors: &[(String, Box<dyn crate::detectors::Detector>)],
    ) -> ParserConfig {
        let active_ids: HashSet<String> =
            enabled_detectors.iter().map(|(id, _)| id.clone()).collect();
        ParserConfig::from_active_detectors(&active_ids)
    }

    /// Core incremental scan logic shared by both `scan_incremental` and `scan_incremental_with_overlays`
    fn scan_incremental_inner(
        &mut self,
        changed: Vec<PathBuf>,
        overlays: Option<HashMap<PathBuf, String>>,
    ) -> Result<IncrementalResult> {
        let start = Instant::now();

        // State keys use the scanner's canonical path form; normalize caller
        // input so lookups match on every platform (verbatim `\\?\` on Windows).
        let changed: Vec<PathBuf> = changed.iter().map(|p| crate::fs::canonicalize(p)).collect();
        let overlays = overlays.map(|ovl| {
            ovl.into_iter()
                .map(|(k, v)| (crate::fs::canonicalize(&k), v))
                .collect()
        });
        let use_overlays = overlays.is_some();

        // Check if config changed - requires full rescan
        if let Some(result) = self.check_config_and_full_rescan(&start)? {
            return Ok(result);
        }

        // 1. Prepare detectors, parser and resolver
        let registry = DetectorRegistry::new();
        let (enabled_detectors, _needs_deep) =
            registry.get_enabled_full(&self.config, &self.state.presets, self.args.all_detectors);

        let parser = ImportParser::new()?;
        let resolver = PathResolver::new(&self.project_root, &self.config);
        let parser_config = self.get_active_parser_config(&enabled_detectors);

        // 2. Update state for changed files
        if let Some(ovl) = overlays {
            self.state.update_files_with_overlays(
                &changed,
                &ovl,
                &parser,
                &parser_config,
                &resolver,
                true, // skip_hash_update = true for overlay files
            )?;
        } else {
            self.state
                .update_files(&changed, &parser, &parser_config, &resolver)?;
        }

        // 3. Get affected files
        let affected = self.state.get_affected_files(&changed);
        let affected_count = affected.len();
        let changed_set: HashSet<PathBuf> = changed.iter().cloned().collect();

        // 4. Invalidate cache for changed files
        self.state
            .file_local_cache
            .retain(|(_, f), _| !changed_set.contains(f));

        // 5. Create context and run detectors (don't cache for overlays)
        let ctx = self.create_analysis_context();
        let cache_file_local = !use_overlays;
        let all_smells = self.run_detectors_incremental(
            &enabled_detectors,
            &registry,
            &ctx,
            &affected,
            cache_file_local,
        );

        Ok(IncrementalResult {
            smells: all_smells,
            affected_files: affected.into_iter().collect(),
            changed_count: changed.len(),
            affected_count,
            analysis_time_ms: start.elapsed().as_millis() as u64,
        })
    }

    /// Invalidate internal state for the given files.
    ///
    /// This should be called when files are deleted or moved to ensure the
    /// dependency graph and symbol caches are up-to-date.
    pub fn invalidate(&mut self, files: &[PathBuf]) {
        for file in files {
            let file = &crate::fs::canonicalize(file);
            self.state.graph_mut().remove_file(file);
            self.state.file_symbols_mut().remove(file);
            self.state.file_metrics_mut().remove(file);
            self.state.function_complexity_mut().remove(file);
            Arc::<FileIgnoredLines>::make_mut(&mut self.state.ignored_lines).remove(file);
            self.state.file_hashes.remove(file);
            self.state.reverse_deps.remove(file);

            // Remove from reverse_deps of other files
            for importers in self.state.reverse_deps.values_mut() {
                importers.remove(file);
            }

            // Invalidate file_local_cache
            self.state.file_local_cache.retain(|(_, f), _| f != file);
        }
    }

    /// Force a full project rescan by clearing the current state.
    pub fn rescan(&mut self) -> Result<ScanResult> {
        self.state.clear();
        self.scan()
    }

    /// Get the list of files affected by changes in the given files.
    ///
    /// This uses the dependency graph to find all files that directly or
    /// transitively depend on the changed files.
    #[must_use]
    pub fn get_affected_files(&self, changed: &[PathBuf]) -> Vec<PathBuf> {
        let changed: Vec<PathBuf> = changed.iter().map(|p| crate::fs::canonicalize(p)).collect();
        self.state
            .get_affected_files(&changed)
            .into_iter()
            .collect()
    }

    /// Get statistics about the current internal state of the analyzer.
    #[must_use]
    pub fn get_state_stats(&self) -> StateStats {
        StateStats {
            files_count: self.state.file_symbols.len(),
            graph_nodes: self.state.graph.node_count(),
            graph_edges: self.state.graph.edge_count(),
        }
    }
}

/// Statistics about the analyzer's internal state.
#[derive(Debug, Clone)]
pub struct StateStats {
    /// Number of files currently tracked in the symbol cache.
    pub files_count: usize,
    /// Number of nodes in the dependency graph.
    pub graph_nodes: usize,
    /// Number of edges in the dependency graph.
    pub graph_edges: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::options::ScanOptions;
    use std::fs;
    use tempfile::{tempdir, TempDir};

    fn setup_test_project() -> Result<(TempDir, PathBuf, PathBuf, PathBuf)> {
        let dir = tempdir()?;
        let project_path = fs::canonicalize(dir.path())?;
        let a_ts = project_path.join("a.ts");
        let b_ts = project_path.join("b.ts");
        fs::write(&a_ts, "export const a = 1;")?;
        fs::write(&b_ts, "import { a } from './a'; export const b = a + 1;")?;
        Ok((dir, project_path, a_ts, b_ts))
    }

    #[test]
    fn test_analyzer_basic_flow() -> Result<()> {
        let (_dir, project_path, a_ts, _b_ts) = setup_test_project()?;
        let mut analyzer = Analyzer::new(&project_path, ScanOptions::default())?;

        // Initial scan
        let result = analyzer.scan()?;
        assert_eq!(result.summary.files_analyzed, 2);

        // Incremental scan (no changes)
        let inc_result = analyzer.scan_incremental(vec![])?;
        assert_eq!(inc_result.changed_count, 0);
        assert_eq!(inc_result.affected_count, 0);

        // Change a.ts
        fs::write(&a_ts, "export const a = 2;")?;
        let inc_result = analyzer.scan_incremental(vec![a_ts])?;

        assert_eq!(inc_result.changed_count, 1);
        assert_eq!(inc_result.affected_count, 2);

        Ok(())
    }

    #[test]
    fn test_scan_incremental_with_overlays() -> Result<()> {
        let (_dir, project_path, a_ts, _b_ts) = setup_test_project()?;
        let mut analyzer = Analyzer::new(&project_path, ScanOptions::default())?;
        analyzer.scan()?;

        // Get initial hash
        let initial_hash = analyzer.state.file_hashes.get(&a_ts).cloned();

        // Analyze with overlay (different content)
        let mut overlays = HashMap::new();
        overlays.insert(a_ts.clone(), "export const a = 'changed';".to_string());

        let result = analyzer.scan_incremental_with_overlays(vec![a_ts.clone()], overlays)?;

        // Hash should NOT change (overlay doesn't affect cache)
        assert_eq!(analyzer.state.file_hashes.get(&a_ts), initial_hash.as_ref());

        // But analysis should work
        assert_eq!(result.changed_count, 1);
        // a.ts changed, b.ts imports a.ts -> both affected
        assert_eq!(result.affected_count, 2);

        Ok(())
    }
}

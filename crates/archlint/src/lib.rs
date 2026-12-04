//! # archlint
//!
//! A powerful architectural linter for TypeScript and JavaScript projects.
//! It detects architectural smells, dependency cycles, and design violations.

pub mod args;
pub mod cache;
#[cfg(feature = "cli")]
pub mod cli;
pub mod commands;
pub mod config;
pub mod detectors;
pub mod diff;
pub mod engine;
pub mod error;
pub mod explain;
pub mod framework;
pub mod fs;
pub mod git_cache;
pub mod glob_expand;
pub mod graph;
pub mod incremental;
pub mod metrics;
#[cfg(not(feature = "cli"))]
pub mod no_cli_mocks;
pub mod package_json;
pub mod parser;
pub mod path_matcher;
pub mod project_root;
pub mod report;
pub mod resolver;
pub mod rule_resolver;
pub mod scanner;
pub mod snapshot;
pub mod tsconfig;
pub mod utils;
#[cfg(feature = "cli")]
pub mod watch;

// Public modules
pub mod api;

// Convenient re-exports for common use
pub use api::{clear_cache, get_detectors, load_config, scan};
pub use api::{
    Analyzer, IncrementalResult, ScanOptions, ScanResult, SmellWithExplanation, StateStats, Summary,
};
pub use api::{ExportInfo, ExportKind, FileInfo, FileMetrics, ImportInfo};

pub use args::{OutputFormat, ScanArgs};
pub use config::Config;
pub use detectors::registry::DetectorInfo;
pub use detectors::{ArchSmell, CodeRange, CycleCluster, LocationDetail, Severity, SmellType};
pub use error::{AnalysisError, Result};
pub use explain::Explanation;
pub use framework::Framework;
pub use report::{AnalysisReport, ArchitectureGrade, GradeLevel};

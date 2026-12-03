import { RuleTester } from 'eslint';

/**
 * Vitest 5 rejects `describe`/`it` calls made from inside a running test.
 * These suites call `RuleTester.run` from an `it` callback after arranging
 * mocks, and RuleTester registers each case with the active runner.
 * Run those cases immediately so the assertions stay in the surrounding test.
 */
const runCaseNow = (_name: string, fn: () => void): void => {
  fn();
};

RuleTester.describe = runCaseNow;
RuleTester.it = runCaseNow;
RuleTester.itOnly = runCaseNow;

export const ruleTester = new RuleTester({
  languageOptions: {
    ecmaVersion: 2022,
    sourceType: 'module',
  },
});

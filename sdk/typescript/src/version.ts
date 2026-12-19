/**
 * The SDK's version, sent in the `User-Agent` header (#856).
 *
 * Keep this equal to `version` in package.json: `npm run version:check`
 * (run by `prebuild` and in CI) fails when they differ, and a unit test
 * asserts the same thing.
 */
export const SDK_VERSION = "0.1.0";

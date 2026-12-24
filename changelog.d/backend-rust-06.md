### Fixed

- OpenBot now detects a missing Claude session when Claude reports it. Previously, it checked the wrong provider.
- The browser proxy now handles host names with accented characters. Previously, the native parser could fail on these names.

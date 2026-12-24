### Fixed

- "Compact context" in a channel works again. Before, it always failed.
- A workflow step can read the answer fields of an agent or a model again. Before, the step failed.
- The state of a message that an agent sent to another agent updates again while the message waits or runs.

### Changed

- OpenBot now uses Rust for more decisions about agents, turns, channels, routines, providers, messaging apps and the browser.

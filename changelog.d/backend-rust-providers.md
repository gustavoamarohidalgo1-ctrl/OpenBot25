### Fixed

- Codex and Muse Spark agents show the same steps, answers and errors as before the move to Rust. Before, some errors, queued messages and stops were different or missing.
- OpenBot hides the secrets of your MCP servers also in tool names, tool results and subagent text of Gemini, Copilot, OpenCode and other ACP agents.
- When a provider program stops by itself, OpenBot also ends the processes that it started, on macOS, Linux and Windows.
- A stop no longer waits without limit when a provider program does not answer.
- A Pi agent shows the reason when the provider refuses a request with a text that is not JSON.

### Changed

- Claude, Codex, Muse Spark, Pi and ACP agents now run only through the Rust programs of OpenBot. The older TypeScript clients are removed.

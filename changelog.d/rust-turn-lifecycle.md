### Fixed

- Codex can now run a queued message when it accepts the message after the previous turn ends. OpenBot keeps the message if the previous turn did not read it.
- A Codex subagent can request approval immediately after it starts. OpenBot checks its parent before it handles the request.
- OpenBot shows the last part of a reply before it shows a provider capacity notice.
- Automatic compaction stops after two attempts that leave the session almost full. You can still start a manual compaction.

### Changed

- OpenBot now uses Rust for more of the message queue, task scheduling, mailbox cleanup, session recovery and Claude and Codex response processing.

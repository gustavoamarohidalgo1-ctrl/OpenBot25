### Changed

- OpenBot now checks channel replies in batches and reads the original task messages once.
- When the chat cache is full, OpenBot now checks one conversation at a time. It keeps active turns and pending messages.

### Fixed

- You can reorder messages in a long queue. Large queues could cause a native operation error.
- OpenBot now finds OpenCode models in both supported model lists.
- OpenCode replies to follow-up messages stay separate. If a turn ends before OpenCode reads the message, OpenBot puts it back in the queue.
- OpenBot keeps OpenCode reasoning and incomplete attempts out of the final answer when a retry succeeds.
- If an ACP provider ignores Stop, OpenBot ends the turn after 10 seconds. It resumes the same session when the provider supports it.

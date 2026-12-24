### Changed

- OpenBot now checks the order of waiting conversations once per scheduling round. User messages keep priority over agent messages.

### Fixed

- OpenBot could show a native operation error when a local MCP server was saved or when a queued message was ready to start.
- After a switch to a backup model, the first model's partial reply now appears before the backup reply.
- After an ACP provider shortens its conversation, OpenBot sends the full channel context with the next message. It previously sent only unread messages.
- A provider error with a non-ASCII character could prevent a switch to the backup model.
- Claude can continue the original request on a backup model when a second background task finishes at a usage limit.
- OpenBot could miss a five-hour usage limit that affected only a background task.

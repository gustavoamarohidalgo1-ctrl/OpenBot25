### Fixed

- OpenBot can now rebuild a chat when an event has no message. Before, the rebuild could fail.
- Chat cleanup now keeps the correct text when one update contains several changes to the same message.
  Before, the chat could show an earlier version of the text after a rebuild.
- OpenBot can now read older messages with accented letters and emoji. These characters could stop a chat rebuild.

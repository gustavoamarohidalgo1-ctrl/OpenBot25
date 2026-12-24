### Security

- OpenBot uses its own Meta app only when you sign in to the MCP server of Meta. Before, another MCP server that named the Meta sign-in page also got it.
- When someone deletes a WhatsApp message for everyone or edits it, OpenBot also changes the saved history. Before, the first text stayed saved.
- OpenBot hides the saved secrets of your MCP servers also when they are part of a web address with special characters.

### Fixed

- The saved messages of your agents open again after a restart when they need more than 16 MB. Before, they did not open.
- One saved message with a damaged emoji no longer stops all agent messages from opening.
- Dashboards, Library folders and workflow folders no longer disappear after a restart when one name has a damaged emoji.
- Long answers of a local MCP server arrive complete. Before, an answer above about 64 KB could be lost.
- Names, addresses, file names, tool steps and answers with accents or emoji no longer stop an action of an agent.
- Agents can add folders, read and search old messages, delete an agent and use a saved browser profile again.
- Agents get the last messages of long channel conversations, and their answers arrive in the channel.
- A message that you queue while an agent works is no longer lost when the agent does not take it.
- When you answer a question late, or change the preview before you approve it, the agent gets your answer.
- The history of imported Claude and Codex chats loads after a compaction. Before, some imports failed.
- An agent moves to the next account of the pool when its Codex workspace has no credits or its account is signed out.
- When Claude stops by itself, its last messages stay in the chat.
- Cursor shows a clear message when you are signed out, have no models or lose the connection. Before, its raw text showed as an answer.
- Kimi Code and OpenCode agents show their reply after a background task, and Kimi keeps its session when you continue a chat.
- OpenCode no longer shows the thinking text of a model as a part of its answer.
- Antigravity shows the full Google verification link and the correct time when a limit resets.
- An agent sees why a tool call was refused, such as an incorrect schedule, folder or address. Before, it got only a general error.
- Agents can call tools without the optional fields.
- Agents can set the icon of a channel, remove its lead and save an MCP server that has no address yet.
- Tools with large or deeply nested forms work, and results with pictures, sound or resources arrive.
- A workflow that waits for your approval shows that it waits.
- Routines accept schedules that run rarely, such as 29 February, and all usual cron forms.
- Webhook filters and event types accept accents and emoji.
- A teammate that owes a reply no longer ends its turn without one, and an agent no longer continues an old plan that you finished.
- The reply to a WhatsApp message that an agent sent reaches that agent.
- WhatsApp files with very long names download on Linux.
- On Windows, OpenBot finds the folders of the providers and the installed agents, and accepts the paths of the workspace.
- The usage report opens faster when you have many agents and a long history.
- A damaged database is reported as damaged. Before, OpenBot reported that it could not check it.
- Finished pictures and videos are counted one time in the product analytics, not two times.

### Changed

- More of the work of the backend runs in Rust, with fewer steps between the app and Rust.

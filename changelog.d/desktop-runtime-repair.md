### Fixed

- OpenBot gives installed AI providers time to start. It can read usage when a provider has no default model.
- Setup reads the current language and server state when they change.
- Long chat replies keep their text when OpenBot needs a larger buffer. A failed save keeps newer text for the next attempt.
- Long messages keep accented letters and emoji. OpenBot no longer adds a line break in the middle of a long line.
- Deleted message attachments stay deleted after you open OpenBot again.
- When you change the reasoning effort and then select the first value again, OpenBot saves that value.
- A scheduled workflow waits if a previous run is still open.
- The browser extension sends a queued X post only to the original account, server and agent. Sign-out clears the queue.

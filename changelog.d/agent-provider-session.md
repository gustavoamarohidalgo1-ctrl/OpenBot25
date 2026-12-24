### Fixed

- OpenCode could lose the agent ID during a tool call. The welcome question could then stop the chat. OpenBot now uses the provider's session ID.
- OpenBot now sends permission requests from the provider process to the approval screen. It cancels pending requests when the turn stops.
- If OpenBot cannot delete a busy agent, the agent keeps its pin. The previous chat opens again if you did not select another chat.
- Gemini now shows the Google sign-in action and opens the local setup page for Antigravity CLI 1.5.31.
- A missing optional folder setting or a successful retry could make a Gemini chat fail. OpenBot now keeps the reply after a successful retry.

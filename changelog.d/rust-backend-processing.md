### Fixed

- Claude history could lose the first character of an answer after a thinking block. OpenBot now keeps the complete answer.
- A change to the queue position could save a redundant conversation update. OpenBot now combines updates when the same empty fields occur in both.
- OpenBot now includes the site name when it checks the size of selected agent memories. Previously a selection could pass the first check and fail when saved.
- The activity time for a repeated provider import could show the original message time. It now shows the time of the incoming update.

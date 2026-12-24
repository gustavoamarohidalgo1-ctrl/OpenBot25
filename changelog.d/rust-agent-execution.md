### Fixed

- A pending save could restore a message deleted after the save was queued. OpenBot now checks for deletions when it saves the conversation.
- A failed update could make OpenBot repeat other updates in the same batch. OpenBot now retries only failed updates that have no newer successful update.
- When OpenBot imported Claude history again, an answered request could appear in chat again. OpenBot now keeps unanswered requests, questions and files visible.
- A streamed edit could move a message to an earlier time when the conversation contained a future timestamp. OpenBot now keeps the saved time in this case.

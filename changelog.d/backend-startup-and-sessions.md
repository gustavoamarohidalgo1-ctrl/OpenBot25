### Fixed

- OpenBot can now select Ultra on ACP models that offer it. Previously, a request could fail before it reached the model.
- A failure to schedule database maintenance no longer makes OpenBot report that a completed save failed.
- The native build now includes the workflow library and can read larger Cargo package lists.
- Local setup could fail when the computer was west of UTC. The catalog now uses a valid local date for ZIP files.
- Local development now prepares all four account service databases. Missing tables could cause sign-in errors.

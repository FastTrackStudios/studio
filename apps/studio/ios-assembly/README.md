# studio-ios-assembly

**Platform assembly (iPhone).** Status: unclear: no workspace crate depends on its library.

Its library names the setlist store over the songs and setlists in the app's own folders, and the lights' link to the machine with the lights (`lights_link`). Its `library-proxies` binary is live: `scripts/bundle/ios.sh` builds it to encode each song's reference for the phone.

- Used by: `scripts/bundle/ios.sh` (the `library-proxies` bin) and this crate's own tests. The phone builds (`studio-ios`, `ignition-ios`, `session-ios`, `signal-ios`) don't list it in their manifests, so whether the library half is still needed isn't visible from here.
- The other assemblies: `apps/studio/desktop-assembly`, `apps/studio-web/web-assembly`.

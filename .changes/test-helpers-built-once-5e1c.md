---
"test-plugins" = "patch"
---

Tests that need a helper program or a plug-in built here ask cargo for it once per test process, not once per test, and not at all when it's newer than its sources or `FTS_TEST_BUILT` names a folder holding it. Twenty tests no longer queue on the target folder's lock behind another build.

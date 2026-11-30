---
"stretch-abi" = "minor"
"stretch-pv" = "minor"
"stretch-wsola" = "minor"
---

Added stretch_abi::Engine and Voice, one engine type whether linked in or loaded from a library; changed stretch-pv and stretch-wsola to export daw_stretch_vtable only with their new plugin feature (build the cdylibs with it), so both can link into one binary

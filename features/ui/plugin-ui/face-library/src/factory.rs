//! The factory packages, carried in the binary: a released app has no
//! source tree to read them from. [`folder`] gives the folder to read:
//! the source folder in a development build (so a saved edit redraws a
//! running window), else a copy unpacked once into a cache folder.

use std::path::{Path, PathBuf};

/// The factory folder in the source tree.
pub const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/factory");

/// Every factory file, by its path in the folder.
pub const FILES: &[(&str, &[u8])] = &[
    ("amp-sim/ac30/face.frame", include_bytes!("../factory/amp-sim/ac30/face.frame")),
    (
        "amp-sim/ac30/face.frame.assets/18bafd10106a96c68e4450b77dd597e76f7342375f2ab5c0dfef4682f6522e75.png",
        include_bytes!("../factory/amp-sim/ac30/face.frame.assets/18bafd10106a96c68e4450b77dd597e76f7342375f2ab5c0dfef4682f6522e75.png"),
    ),
    (
        "amp-sim/ac30/face.frame.assets/7408a12a11714f1e48619160330b2281e5dfa177debbc74d19241a112bc2a817.png",
        include_bytes!("../factory/amp-sim/ac30/face.frame.assets/7408a12a11714f1e48619160330b2281e5dfa177debbc74d19241a112bc2a817.png"),
    ),
    (
        "amp-sim/ac30/face.frame.assets/c5abf078390fc4f057c976a9c906686aca4a6c11641c385f1ae3852206546090.png",
        include_bytes!("../factory/amp-sim/ac30/face.frame.assets/c5abf078390fc4f057c976a9c906686aca4a6c11641c385f1ae3852206546090.png"),
    ),
    (
        "amp-sim/ac30/face.frame.assets/manifest.json",
        include_bytes!("../factory/amp-sim/ac30/face.frame.assets/manifest.json"),
    ),
    ("amp-sim/ac30/face.styx", include_bytes!("../factory/amp-sim/ac30/face.styx")),
    (
        "amp-sim/deluxe-reverb/face.frame",
        include_bytes!("../factory/amp-sim/deluxe-reverb/face.frame"),
    ),
    (
        "amp-sim/deluxe-reverb/face.frame.assets/5e2d87e4a5245717f6d91ef1042ce6f5c56213b483286be948c17a11bef3ad45.png",
        include_bytes!(
            "../factory/amp-sim/deluxe-reverb/face.frame.assets/5e2d87e4a5245717f6d91ef1042ce6f5c56213b483286be948c17a11bef3ad45.png"
        ),
    ),
    (
        "amp-sim/deluxe-reverb/face.frame.assets/7408a12a11714f1e48619160330b2281e5dfa177debbc74d19241a112bc2a817.png",
        include_bytes!(
            "../factory/amp-sim/deluxe-reverb/face.frame.assets/7408a12a11714f1e48619160330b2281e5dfa177debbc74d19241a112bc2a817.png"
        ),
    ),
    (
        "amp-sim/deluxe-reverb/face.frame.assets/d9027440be86dcba140dae48d77b6dc1387c71b3243f3d491e0e85a2a3e55410.png",
        include_bytes!(
            "../factory/amp-sim/deluxe-reverb/face.frame.assets/d9027440be86dcba140dae48d77b6dc1387c71b3243f3d491e0e85a2a3e55410.png"
        ),
    ),
    (
        "amp-sim/deluxe-reverb/face.frame.assets/manifest.json",
        include_bytes!("../factory/amp-sim/deluxe-reverb/face.frame.assets/manifest.json"),
    ),
    (
        "amp-sim/deluxe-reverb/face.styx",
        include_bytes!("../factory/amp-sim/deluxe-reverb/face.styx"),
    ),
    (
        "amp-sim/dumble-ods/face.frame",
        include_bytes!("../factory/amp-sim/dumble-ods/face.frame"),
    ),
    (
        "amp-sim/dumble-ods/face.frame.assets/102bd3071da07bacfb8b3779503048881d6a3c383ac09c30202ddca9c5b492cd.png",
        include_bytes!(
            "../factory/amp-sim/dumble-ods/face.frame.assets/102bd3071da07bacfb8b3779503048881d6a3c383ac09c30202ddca9c5b492cd.png"
        ),
    ),
    (
        "amp-sim/dumble-ods/face.frame.assets/c5abf078390fc4f057c976a9c906686aca4a6c11641c385f1ae3852206546090.png",
        include_bytes!(
            "../factory/amp-sim/dumble-ods/face.frame.assets/c5abf078390fc4f057c976a9c906686aca4a6c11641c385f1ae3852206546090.png"
        ),
    ),
    (
        "amp-sim/dumble-ods/face.frame.assets/d51ba20ea6f62f2c8fd0d6539c42fb11b5832c4d0168e26769a48d0e189d39e6.png",
        include_bytes!(
            "../factory/amp-sim/dumble-ods/face.frame.assets/d51ba20ea6f62f2c8fd0d6539c42fb11b5832c4d0168e26769a48d0e189d39e6.png"
        ),
    ),
    (
        "amp-sim/dumble-ods/face.frame.assets/manifest.json",
        include_bytes!("../factory/amp-sim/dumble-ods/face.frame.assets/manifest.json"),
    ),
    (
        "amp-sim/dumble-ods/face.styx",
        include_bytes!("../factory/amp-sim/dumble-ods/face.styx"),
    ),
    (
        "amp-sim/dumble-sss/face.frame",
        include_bytes!("../factory/amp-sim/dumble-sss/face.frame"),
    ),
    (
        "amp-sim/dumble-sss/face.frame.assets/102bd3071da07bacfb8b3779503048881d6a3c383ac09c30202ddca9c5b492cd.png",
        include_bytes!(
            "../factory/amp-sim/dumble-sss/face.frame.assets/102bd3071da07bacfb8b3779503048881d6a3c383ac09c30202ddca9c5b492cd.png"
        ),
    ),
    (
        "amp-sim/dumble-sss/face.frame.assets/c5abf078390fc4f057c976a9c906686aca4a6c11641c385f1ae3852206546090.png",
        include_bytes!(
            "../factory/amp-sim/dumble-sss/face.frame.assets/c5abf078390fc4f057c976a9c906686aca4a6c11641c385f1ae3852206546090.png"
        ),
    ),
    (
        "amp-sim/dumble-sss/face.frame.assets/d51ba20ea6f62f2c8fd0d6539c42fb11b5832c4d0168e26769a48d0e189d39e6.png",
        include_bytes!(
            "../factory/amp-sim/dumble-sss/face.frame.assets/d51ba20ea6f62f2c8fd0d6539c42fb11b5832c4d0168e26769a48d0e189d39e6.png"
        ),
    ),
    (
        "amp-sim/dumble-sss/face.frame.assets/manifest.json",
        include_bytes!("../factory/amp-sim/dumble-sss/face.frame.assets/manifest.json"),
    ),
    (
        "amp-sim/dumble-sss/face.styx",
        include_bytes!("../factory/amp-sim/dumble-sss/face.styx"),
    ),
    ("amp-sim/pro/face.frame", include_bytes!("../factory/amp-sim/pro/face.frame")),
    ("amp-sim/pro/face.styx", include_bytes!("../factory/amp-sim/pro/face.styx")),
    ("amp-sim/trio/face.frame", include_bytes!("../factory/amp-sim/trio/face.frame")),
    (
        "amp-sim/trio/face.frame.assets/102bd3071da07bacfb8b3779503048881d6a3c383ac09c30202ddca9c5b492cd.png",
        include_bytes!("../factory/amp-sim/trio/face.frame.assets/102bd3071da07bacfb8b3779503048881d6a3c383ac09c30202ddca9c5b492cd.png"),
    ),
    (
        "amp-sim/trio/face.frame.assets/45424635dc52e10478ab7243f1226ae7513438b291fceff5d3ec52a72debfa4e.png",
        include_bytes!("../factory/amp-sim/trio/face.frame.assets/45424635dc52e10478ab7243f1226ae7513438b291fceff5d3ec52a72debfa4e.png"),
    ),
    (
        "amp-sim/trio/face.frame.assets/5e2d87e4a5245717f6d91ef1042ce6f5c56213b483286be948c17a11bef3ad45.png",
        include_bytes!("../factory/amp-sim/trio/face.frame.assets/5e2d87e4a5245717f6d91ef1042ce6f5c56213b483286be948c17a11bef3ad45.png"),
    ),
    (
        "amp-sim/trio/face.frame.assets/7408a12a11714f1e48619160330b2281e5dfa177debbc74d19241a112bc2a817.png",
        include_bytes!("../factory/amp-sim/trio/face.frame.assets/7408a12a11714f1e48619160330b2281e5dfa177debbc74d19241a112bc2a817.png"),
    ),
    (
        "amp-sim/trio/face.frame.assets/c5abf078390fc4f057c976a9c906686aca4a6c11641c385f1ae3852206546090.png",
        include_bytes!("../factory/amp-sim/trio/face.frame.assets/c5abf078390fc4f057c976a9c906686aca4a6c11641c385f1ae3852206546090.png"),
    ),
    (
        "amp-sim/trio/face.frame.assets/d51ba20ea6f62f2c8fd0d6539c42fb11b5832c4d0168e26769a48d0e189d39e6.png",
        include_bytes!("../factory/amp-sim/trio/face.frame.assets/d51ba20ea6f62f2c8fd0d6539c42fb11b5832c4d0168e26769a48d0e189d39e6.png"),
    ),
    (
        "amp-sim/trio/face.frame.assets/d9027440be86dcba140dae48d77b6dc1387c71b3243f3d491e0e85a2a3e55410.png",
        include_bytes!("../factory/amp-sim/trio/face.frame.assets/d9027440be86dcba140dae48d77b6dc1387c71b3243f3d491e0e85a2a3e55410.png"),
    ),
    (
        "amp-sim/trio/face.frame.assets/manifest.json",
        include_bytes!("../factory/amp-sim/trio/face.frame.assets/manifest.json"),
    ),
    ("amp-sim/trio/face.styx", include_bytes!("../factory/amp-sim/trio/face.styx")),
    (
        "amp-sim/twin-reverb/face.frame",
        include_bytes!("../factory/amp-sim/twin-reverb/face.frame"),
    ),
    (
        "amp-sim/twin-reverb/face.frame.assets/5e2d87e4a5245717f6d91ef1042ce6f5c56213b483286be948c17a11bef3ad45.png",
        include_bytes!(
            "../factory/amp-sim/twin-reverb/face.frame.assets/5e2d87e4a5245717f6d91ef1042ce6f5c56213b483286be948c17a11bef3ad45.png"
        ),
    ),
    (
        "amp-sim/twin-reverb/face.frame.assets/7408a12a11714f1e48619160330b2281e5dfa177debbc74d19241a112bc2a817.png",
        include_bytes!(
            "../factory/amp-sim/twin-reverb/face.frame.assets/7408a12a11714f1e48619160330b2281e5dfa177debbc74d19241a112bc2a817.png"
        ),
    ),
    (
        "amp-sim/twin-reverb/face.frame.assets/d9027440be86dcba140dae48d77b6dc1387c71b3243f3d491e0e85a2a3e55410.png",
        include_bytes!(
            "../factory/amp-sim/twin-reverb/face.frame.assets/d9027440be86dcba140dae48d77b6dc1387c71b3243f3d491e0e85a2a3e55410.png"
        ),
    ),
    (
        "amp-sim/twin-reverb/face.frame.assets/manifest.json",
        include_bytes!("../factory/amp-sim/twin-reverb/face.frame.assets/manifest.json"),
    ),
    (
        "amp-sim/twin-reverb/face.styx",
        include_bytes!("../factory/amp-sim/twin-reverb/face.styx"),
    ),
    (
        "amp-sim/two-rock/face.frame",
        include_bytes!("../factory/amp-sim/two-rock/face.frame"),
    ),
    (
        "amp-sim/two-rock/face.frame.assets/45424635dc52e10478ab7243f1226ae7513438b291fceff5d3ec52a72debfa4e.png",
        include_bytes!(
            "../factory/amp-sim/two-rock/face.frame.assets/45424635dc52e10478ab7243f1226ae7513438b291fceff5d3ec52a72debfa4e.png"
        ),
    ),
    (
        "amp-sim/two-rock/face.frame.assets/d51ba20ea6f62f2c8fd0d6539c42fb11b5832c4d0168e26769a48d0e189d39e6.png",
        include_bytes!(
            "../factory/amp-sim/two-rock/face.frame.assets/d51ba20ea6f62f2c8fd0d6539c42fb11b5832c4d0168e26769a48d0e189d39e6.png"
        ),
    ),
    (
        "amp-sim/two-rock/face.frame.assets/d9027440be86dcba140dae48d77b6dc1387c71b3243f3d491e0e85a2a3e55410.png",
        include_bytes!(
            "../factory/amp-sim/two-rock/face.frame.assets/d9027440be86dcba140dae48d77b6dc1387c71b3243f3d491e0e85a2a3e55410.png"
        ),
    ),
    (
        "amp-sim/two-rock/face.frame.assets/manifest.json",
        include_bytes!("../factory/amp-sim/two-rock/face.frame.assets/manifest.json"),
    ),
    (
        "amp-sim/two-rock/face.styx",
        include_bytes!("../factory/amp-sim/two-rock/face.styx"),
    ),
    (
        "amp-sim/vibroverb/face.frame",
        include_bytes!("../factory/amp-sim/vibroverb/face.frame"),
    ),
    (
        "amp-sim/vibroverb/face.frame.assets/5e2d87e4a5245717f6d91ef1042ce6f5c56213b483286be948c17a11bef3ad45.png",
        include_bytes!(
            "../factory/amp-sim/vibroverb/face.frame.assets/5e2d87e4a5245717f6d91ef1042ce6f5c56213b483286be948c17a11bef3ad45.png"
        ),
    ),
    (
        "amp-sim/vibroverb/face.frame.assets/7408a12a11714f1e48619160330b2281e5dfa177debbc74d19241a112bc2a817.png",
        include_bytes!(
            "../factory/amp-sim/vibroverb/face.frame.assets/7408a12a11714f1e48619160330b2281e5dfa177debbc74d19241a112bc2a817.png"
        ),
    ),
    (
        "amp-sim/vibroverb/face.frame.assets/d9027440be86dcba140dae48d77b6dc1387c71b3243f3d491e0e85a2a3e55410.png",
        include_bytes!(
            "../factory/amp-sim/vibroverb/face.frame.assets/d9027440be86dcba140dae48d77b6dc1387c71b3243f3d491e0e85a2a3e55410.png"
        ),
    ),
    (
        "amp-sim/vibroverb/face.frame.assets/manifest.json",
        include_bytes!("../factory/amp-sim/vibroverb/face.frame.assets/manifest.json"),
    ),
    (
        "amp-sim/vibroverb/face.styx",
        include_bytes!("../factory/amp-sim/vibroverb/face.styx"),
    ),
    ("cab/2x12/face.frame", include_bytes!("../factory/cab/2x12/face.frame")),
    (
        "cab/2x12/face.frame.assets/45424635dc52e10478ab7243f1226ae7513438b291fceff5d3ec52a72debfa4e.png",
        include_bytes!("../factory/cab/2x12/face.frame.assets/45424635dc52e10478ab7243f1226ae7513438b291fceff5d3ec52a72debfa4e.png"),
    ),
    (
        "cab/2x12/face.frame.assets/c5abf078390fc4f057c976a9c906686aca4a6c11641c385f1ae3852206546090.png",
        include_bytes!("../factory/cab/2x12/face.frame.assets/c5abf078390fc4f057c976a9c906686aca4a6c11641c385f1ae3852206546090.png"),
    ),
    (
        "cab/2x12/face.frame.assets/d51ba20ea6f62f2c8fd0d6539c42fb11b5832c4d0168e26769a48d0e189d39e6.png",
        include_bytes!("../factory/cab/2x12/face.frame.assets/d51ba20ea6f62f2c8fd0d6539c42fb11b5832c4d0168e26769a48d0e189d39e6.png"),
    ),
    (
        "cab/2x12/face.frame.assets/manifest.json",
        include_bytes!("../factory/cab/2x12/face.frame.assets/manifest.json"),
    ),
    ("cab/2x12/face.styx", include_bytes!("../factory/cab/2x12/face.styx")),
    ("cab/pro/face.frame", include_bytes!("../factory/cab/pro/face.frame")),
    ("cab/pro/face.styx", include_bytes!("../factory/cab/pro/face.styx")),
    ("comp/1176-ln/face.frame", include_bytes!("../factory/comp/1176-ln/face.frame")),
    (
        "comp/1176-ln/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl",
        include_bytes!("../factory/comp/1176-ln/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl"),
    ),
    (
        "comp/1176-ln/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl",
        include_bytes!("../factory/comp/1176-ln/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl"),
    ),
    (
        "comp/1176-ln/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl",
        include_bytes!("../factory/comp/1176-ln/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl"),
    ),
    (
        "comp/1176-ln/face.frame.assets/manifest.json",
        include_bytes!("../factory/comp/1176-ln/face.frame.assets/manifest.json"),
    ),
    ("comp/1176-ln/face.styx", include_bytes!("../factory/comp/1176-ln/face.styx")),
    (
        "comp/1176-silver/face.frame",
        include_bytes!("../factory/comp/1176-silver/face.frame"),
    ),
    (
        "comp/1176-silver/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl",
        include_bytes!(
            "../factory/comp/1176-silver/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl"
        ),
    ),
    (
        "comp/1176-silver/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl",
        include_bytes!(
            "../factory/comp/1176-silver/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl"
        ),
    ),
    (
        "comp/1176-silver/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl",
        include_bytes!(
            "../factory/comp/1176-silver/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl"
        ),
    ),
    (
        "comp/1176-silver/face.frame.assets/manifest.json",
        include_bytes!("../factory/comp/1176-silver/face.frame.assets/manifest.json"),
    ),
    (
        "comp/1176-silver/face.styx",
        include_bytes!("../factory/comp/1176-silver/face.styx"),
    ),
    ("comp/1176/face.frame", include_bytes!("../factory/comp/1176/face.frame")),
    (
        "comp/1176/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl",
        include_bytes!("../factory/comp/1176/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl"),
    ),
    (
        "comp/1176/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl",
        include_bytes!("../factory/comp/1176/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl"),
    ),
    (
        "comp/1176/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl",
        include_bytes!("../factory/comp/1176/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl"),
    ),
    (
        "comp/1176/face.frame.assets/manifest.json",
        include_bytes!("../factory/comp/1176/face.frame.assets/manifest.json"),
    ),
    ("comp/1176/face.styx", include_bytes!("../factory/comp/1176/face.styx")),
    ("comp/cl1b/face.frame", include_bytes!("../factory/comp/cl1b/face.frame")),
    (
        "comp/cl1b/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl",
        include_bytes!("../factory/comp/cl1b/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl"),
    ),
    (
        "comp/cl1b/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl",
        include_bytes!("../factory/comp/cl1b/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl"),
    ),
    (
        "comp/cl1b/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl",
        include_bytes!("../factory/comp/cl1b/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl"),
    ),
    (
        "comp/cl1b/face.frame.assets/manifest.json",
        include_bytes!("../factory/comp/cl1b/face.frame.assets/manifest.json"),
    ),
    ("comp/cl1b/face.styx", include_bytes!("../factory/comp/cl1b/face.styx")),
    ("comp/dbx160/face.frame", include_bytes!("../factory/comp/dbx160/face.frame")),
    (
        "comp/dbx160/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl",
        include_bytes!("../factory/comp/dbx160/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl"),
    ),
    (
        "comp/dbx160/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl",
        include_bytes!("../factory/comp/dbx160/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl"),
    ),
    (
        "comp/dbx160/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl",
        include_bytes!("../factory/comp/dbx160/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl"),
    ),
    (
        "comp/dbx160/face.frame.assets/manifest.json",
        include_bytes!("../factory/comp/dbx160/face.frame.assets/manifest.json"),
    ),
    ("comp/dbx160/face.styx", include_bytes!("../factory/comp/dbx160/face.styx")),
    (
        "comp/distressor/face.frame",
        include_bytes!("../factory/comp/distressor/face.frame"),
    ),
    ("comp/distressor/face.styx", include_bytes!("../factory/comp/distressor/face.styx")),
    (
        "comp/fairchild670/face.frame",
        include_bytes!("../factory/comp/fairchild670/face.frame"),
    ),
    (
        "comp/fairchild670/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl",
        include_bytes!(
            "../factory/comp/fairchild670/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl"
        ),
    ),
    (
        "comp/fairchild670/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl",
        include_bytes!(
            "../factory/comp/fairchild670/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl"
        ),
    ),
    (
        "comp/fairchild670/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl",
        include_bytes!(
            "../factory/comp/fairchild670/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl"
        ),
    ),
    (
        "comp/fairchild670/face.frame.assets/manifest.json",
        include_bytes!("../factory/comp/fairchild670/face.frame.assets/manifest.json"),
    ),
    (
        "comp/fairchild670/face.styx",
        include_bytes!("../factory/comp/fairchild670/face.styx"),
    ),
    ("comp/la2a-gray/face.frame", include_bytes!("../factory/comp/la2a-gray/face.frame")),
    (
        "comp/la2a-gray/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl",
        include_bytes!("../factory/comp/la2a-gray/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl"),
    ),
    (
        "comp/la2a-gray/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl",
        include_bytes!("../factory/comp/la2a-gray/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl"),
    ),
    (
        "comp/la2a-gray/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl",
        include_bytes!("../factory/comp/la2a-gray/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl"),
    ),
    (
        "comp/la2a-gray/face.frame.assets/manifest.json",
        include_bytes!("../factory/comp/la2a-gray/face.frame.assets/manifest.json"),
    ),
    ("comp/la2a-gray/face.styx", include_bytes!("../factory/comp/la2a-gray/face.styx")),
    ("comp/pro/face.frame", include_bytes!("../factory/comp/pro/face.frame")),
    (
        "comp/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/comp/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "comp/pro/face.frame.assets/manifest.json",
        include_bytes!("../factory/comp/pro/face.frame.assets/manifest.json"),
    ),
    ("comp/pro/face.styx", include_bytes!("../factory/comp/pro/face.styx")),
    ("comp/pro/strip.frame", include_bytes!("../factory/comp/pro/strip.frame")),
    (
        "comp/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/comp/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "comp/pro/strip.frame.assets/manifest.json",
        include_bytes!("../factory/comp/pro/strip.frame.assets/manifest.json"),
    ),
    ("comp/pro/tablet.frame", include_bytes!("../factory/comp/pro/tablet.frame")),
    (
        "comp/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/comp/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "comp/pro/tablet.frame.assets/manifest.json",
        include_bytes!("../factory/comp/pro/tablet.frame.assets/manifest.json"),
    ),
    ("comp/ssl-bus/face.frame", include_bytes!("../factory/comp/ssl-bus/face.frame")),
    (
        "comp/ssl-bus/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl",
        include_bytes!("../factory/comp/ssl-bus/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl"),
    ),
    (
        "comp/ssl-bus/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl",
        include_bytes!("../factory/comp/ssl-bus/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl"),
    ),
    (
        "comp/ssl-bus/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl",
        include_bytes!("../factory/comp/ssl-bus/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl"),
    ),
    (
        "comp/ssl-bus/face.frame.assets/manifest.json",
        include_bytes!("../factory/comp/ssl-bus/face.frame.assets/manifest.json"),
    ),
    ("comp/ssl-bus/face.styx", include_bytes!("../factory/comp/ssl-bus/face.styx")),
    ("comp/vari-mu/face.frame", include_bytes!("../factory/comp/vari-mu/face.frame")),
    (
        "comp/vari-mu/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl",
        include_bytes!("../factory/comp/vari-mu/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl"),
    ),
    (
        "comp/vari-mu/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl",
        include_bytes!("../factory/comp/vari-mu/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl"),
    ),
    (
        "comp/vari-mu/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl",
        include_bytes!("../factory/comp/vari-mu/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl"),
    ),
    (
        "comp/vari-mu/face.frame.assets/manifest.json",
        include_bytes!("../factory/comp/vari-mu/face.frame.assets/manifest.json"),
    ),
    ("comp/vari-mu/face.styx", include_bytes!("../factory/comp/vari-mu/face.styx")),
    ("de-esser/pro/face.frame", include_bytes!("../factory/de-esser/pro/face.frame")),
    (
        "de-esser/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/de-esser/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "de-esser/pro/face.frame.assets/manifest.json",
        include_bytes!("../factory/de-esser/pro/face.frame.assets/manifest.json"),
    ),
    ("de-esser/pro/face.styx", include_bytes!("../factory/de-esser/pro/face.styx")),
    ("de-esser/pro/strip.frame", include_bytes!("../factory/de-esser/pro/strip.frame")),
    (
        "de-esser/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/de-esser/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "de-esser/pro/strip.frame.assets/manifest.json",
        include_bytes!("../factory/de-esser/pro/strip.frame.assets/manifest.json"),
    ),
    ("de-esser/pro/tablet.frame", include_bytes!("../factory/de-esser/pro/tablet.frame")),
    (
        "de-esser/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/de-esser/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "de-esser/pro/tablet.frame.assets/manifest.json",
        include_bytes!("../factory/de-esser/pro/tablet.frame.assets/manifest.json"),
    ),
    ("delay/analog/face.frame", include_bytes!("../factory/delay/analog/face.frame")),
    (
        "delay/analog/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/delay/analog/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "delay/analog/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/analog/face.frame.assets/manifest.json"),
    ),
    ("delay/analog/face.styx", include_bytes!("../factory/delay/analog/face.styx")),
    ("delay/digital/face.frame", include_bytes!("../factory/delay/digital/face.frame")),
    (
        "delay/digital/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/delay/digital/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "delay/digital/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/digital/face.frame.assets/manifest.json"),
    ),
    ("delay/digital/face.styx", include_bytes!("../factory/delay/digital/face.styx")),
    ("delay/drum/face.frame", include_bytes!("../factory/delay/drum/face.frame")),
    (
        "delay/drum/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl",
        include_bytes!("../factory/delay/drum/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl"),
    ),
    (
        "delay/drum/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/drum/face.frame.assets/manifest.json"),
    ),
    ("delay/drum/face.styx", include_bytes!("../factory/delay/drum/face.styx")),
    ("delay/filter/face.frame", include_bytes!("../factory/delay/filter/face.frame")),
    (
        "delay/filter/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/delay/filter/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "delay/filter/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/filter/face.frame.assets/manifest.json"),
    ),
    ("delay/filter/face.styx", include_bytes!("../factory/delay/filter/face.styx")),
    ("delay/ice/face.frame", include_bytes!("../factory/delay/ice/face.frame")),
    (
        "delay/ice/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl",
        include_bytes!("../factory/delay/ice/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl"),
    ),
    (
        "delay/ice/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/delay/ice/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "delay/ice/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/ice/face.frame.assets/manifest.json"),
    ),
    ("delay/ice/face.styx", include_bytes!("../factory/delay/ice/face.styx")),
    ("delay/lo-fi/face.frame", include_bytes!("../factory/delay/lo-fi/face.frame")),
    (
        "delay/lo-fi/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/delay/lo-fi/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "delay/lo-fi/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/lo-fi/face.frame.assets/manifest.json"),
    ),
    ("delay/lo-fi/face.styx", include_bytes!("../factory/delay/lo-fi/face.styx")),
    ("delay/multitap/face.frame", include_bytes!("../factory/delay/multitap/face.frame")),
    (
        "delay/multitap/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/delay/multitap/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "delay/multitap/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/multitap/face.frame.assets/manifest.json"),
    ),
    ("delay/multitap/face.styx", include_bytes!("../factory/delay/multitap/face.styx")),
    ("delay/oil-can/face.frame", include_bytes!("../factory/delay/oil-can/face.frame")),
    (
        "delay/oil-can/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl",
        include_bytes!("../factory/delay/oil-can/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl"),
    ),
    (
        "delay/oil-can/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/oil-can/face.frame.assets/manifest.json"),
    ),
    ("delay/oil-can/face.styx", include_bytes!("../factory/delay/oil-can/face.styx")),
    ("delay/pro/face.frame", include_bytes!("../factory/delay/pro/face.frame")),
    (
        "delay/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/delay/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "delay/pro/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/pro/face.frame.assets/manifest.json"),
    ),
    ("delay/pro/face.styx", include_bytes!("../factory/delay/pro/face.styx")),
    ("delay/pro/strip.frame", include_bytes!("../factory/delay/pro/strip.frame")),
    (
        "delay/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/delay/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "delay/pro/strip.frame.assets/manifest.json",
        include_bytes!("../factory/delay/pro/strip.frame.assets/manifest.json"),
    ),
    ("delay/pro/tablet.frame", include_bytes!("../factory/delay/pro/tablet.frame")),
    (
        "delay/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/delay/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "delay/pro/tablet.frame.assets/manifest.json",
        include_bytes!("../factory/delay/pro/tablet.frame.assets/manifest.json"),
    ),
    ("delay/reverse/face.frame", include_bytes!("../factory/delay/reverse/face.frame")),
    (
        "delay/reverse/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/delay/reverse/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "delay/reverse/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/reverse/face.frame.assets/manifest.json"),
    ),
    ("delay/reverse/face.styx", include_bytes!("../factory/delay/reverse/face.styx")),
    ("delay/rhythm/face.frame", include_bytes!("../factory/delay/rhythm/face.frame")),
    (
        "delay/rhythm/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/delay/rhythm/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "delay/rhythm/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/rhythm/face.frame.assets/manifest.json"),
    ),
    ("delay/rhythm/face.styx", include_bytes!("../factory/delay/rhythm/face.styx")),
    ("delay/shimmer/face.frame", include_bytes!("../factory/delay/shimmer/face.frame")),
    (
        "delay/shimmer/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/delay/shimmer/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "delay/shimmer/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/shimmer/face.frame.assets/manifest.json"),
    ),
    ("delay/shimmer/face.styx", include_bytes!("../factory/delay/shimmer/face.styx")),
    ("delay/spectral/face.frame", include_bytes!("../factory/delay/spectral/face.frame")),
    (
        "delay/spectral/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/delay/spectral/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "delay/spectral/face.frame.assets/manifest.json",
        include_bytes!("../factory/delay/spectral/face.frame.assets/manifest.json"),
    ),
    ("delay/spectral/face.styx", include_bytes!("../factory/delay/spectral/face.styx")),
    ("delay/tape/face.frame", include_bytes!("../factory/delay/tape/face.frame")),
    ("delay/tape/face.styx", include_bytes!("../factory/delay/tape/face.styx")),
    ("eq/api-550a/face.frame", include_bytes!("../factory/eq/api-550a/face.frame")),
    ("eq/api-550a/face.styx", include_bytes!("../factory/eq/api-550a/face.styx")),
    ("eq/neve-1073/face.frame", include_bytes!("../factory/eq/neve-1073/face.frame")),
    ("eq/neve-1073/face.styx", include_bytes!("../factory/eq/neve-1073/face.styx")),
    ("eq/pro/face.frame", include_bytes!("../factory/eq/pro/face.frame")),
    (
        "eq/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/eq/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "eq/pro/face.frame.assets/manifest.json",
        include_bytes!("../factory/eq/pro/face.frame.assets/manifest.json"),
    ),
    ("eq/pro/face.styx", include_bytes!("../factory/eq/pro/face.styx")),
    ("eq/pro/strip.frame", include_bytes!("../factory/eq/pro/strip.frame")),
    (
        "eq/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/eq/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "eq/pro/strip.frame.assets/manifest.json",
        include_bytes!("../factory/eq/pro/strip.frame.assets/manifest.json"),
    ),
    ("eq/pro/tablet.frame", include_bytes!("../factory/eq/pro/tablet.frame")),
    (
        "eq/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/eq/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "eq/pro/tablet.frame.assets/manifest.json",
        include_bytes!("../factory/eq/pro/tablet.frame.assets/manifest.json"),
    ),
    ("eq/pultec/face.frame", include_bytes!("../factory/eq/pultec/face.frame")),
    ("eq/pultec/face.styx", include_bytes!("../factory/eq/pultec/face.styx")),
    ("eq/ssl-e/face.frame", include_bytes!("../factory/eq/ssl-e/face.frame")),
    ("eq/ssl-e/face.styx", include_bytes!("../factory/eq/ssl-e/face.styx")),
    ("eq/ssl-g/face.frame", include_bytes!("../factory/eq/ssl-g/face.frame")),
    ("eq/ssl-g/face.styx", include_bytes!("../factory/eq/ssl-g/face.styx")),
    ("gate/pro/face.frame", include_bytes!("../factory/gate/pro/face.frame")),
    (
        "gate/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/gate/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "gate/pro/face.frame.assets/manifest.json",
        include_bytes!("../factory/gate/pro/face.frame.assets/manifest.json"),
    ),
    ("gate/pro/face.styx", include_bytes!("../factory/gate/pro/face.styx")),
    ("gate/pro/strip.frame", include_bytes!("../factory/gate/pro/strip.frame")),
    (
        "gate/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/gate/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "gate/pro/strip.frame.assets/manifest.json",
        include_bytes!("../factory/gate/pro/strip.frame.assets/manifest.json"),
    ),
    ("gate/pro/tablet.frame", include_bytes!("../factory/gate/pro/tablet.frame")),
    (
        "gate/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/gate/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "gate/pro/tablet.frame.assets/manifest.json",
        include_bytes!("../factory/gate/pro/tablet.frame.assets/manifest.json"),
    ),
    ("limiter/pro/face.frame", include_bytes!("../factory/limiter/pro/face.frame")),
    (
        "limiter/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/limiter/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "limiter/pro/face.frame.assets/manifest.json",
        include_bytes!("../factory/limiter/pro/face.frame.assets/manifest.json"),
    ),
    ("limiter/pro/face.styx", include_bytes!("../factory/limiter/pro/face.styx")),
    ("limiter/pro/strip.frame", include_bytes!("../factory/limiter/pro/strip.frame")),
    (
        "limiter/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/limiter/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "limiter/pro/strip.frame.assets/manifest.json",
        include_bytes!("../factory/limiter/pro/strip.frame.assets/manifest.json"),
    ),
    ("limiter/pro/tablet.frame", include_bytes!("../factory/limiter/pro/tablet.frame")),
    (
        "limiter/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/limiter/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "limiter/pro/tablet.frame.assets/manifest.json",
        include_bytes!("../factory/limiter/pro/tablet.frame.assets/manifest.json"),
    ),
    (
        "master-limiter/pro/face.frame",
        include_bytes!("../factory/master-limiter/pro/face.frame"),
    ),
    (
        "master-limiter/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!(
            "../factory/master-limiter/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"
        ),
    ),
    (
        "master-limiter/pro/face.frame.assets/manifest.json",
        include_bytes!("../factory/master-limiter/pro/face.frame.assets/manifest.json"),
    ),
    (
        "master-limiter/pro/face.styx",
        include_bytes!("../factory/master-limiter/pro/face.styx"),
    ),
    (
        "master-limiter/pro/strip.frame",
        include_bytes!("../factory/master-limiter/pro/strip.frame"),
    ),
    (
        "master-limiter/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!(
            "../factory/master-limiter/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"
        ),
    ),
    (
        "master-limiter/pro/strip.frame.assets/manifest.json",
        include_bytes!("../factory/master-limiter/pro/strip.frame.assets/manifest.json"),
    ),
    (
        "master-limiter/pro/tablet.frame",
        include_bytes!("../factory/master-limiter/pro/tablet.frame"),
    ),
    (
        "master-limiter/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!(
            "../factory/master-limiter/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"
        ),
    ),
    (
        "master-limiter/pro/tablet.frame.assets/manifest.json",
        include_bytes!("../factory/master-limiter/pro/tablet.frame.assets/manifest.json"),
    ),
    (
        "modulation/chorus/face.frame",
        include_bytes!("../factory/modulation/chorus/face.frame"),
    ),
    (
        "modulation/chorus/face.styx",
        include_bytes!("../factory/modulation/chorus/face.styx"),
    ),
    (
        "modulation/flanger/face.frame",
        include_bytes!("../factory/modulation/flanger/face.frame"),
    ),
    (
        "modulation/flanger/face.styx",
        include_bytes!("../factory/modulation/flanger/face.styx"),
    ),
    (
        "modulation/phaser/face.frame",
        include_bytes!("../factory/modulation/phaser/face.frame"),
    ),
    (
        "modulation/phaser/face.styx",
        include_bytes!("../factory/modulation/phaser/face.styx"),
    ),
    ("modulation/pro/face.frame", include_bytes!("../factory/modulation/pro/face.frame")),
    ("modulation/pro/face.styx", include_bytes!("../factory/modulation/pro/face.styx")),
    (
        "modulation/rotary/face.frame",
        include_bytes!("../factory/modulation/rotary/face.frame"),
    ),
    (
        "modulation/rotary/face.styx",
        include_bytes!("../factory/modulation/rotary/face.styx"),
    ),
    (
        "modulation/tremolo-harmonic/face.frame",
        include_bytes!("../factory/modulation/tremolo-harmonic/face.frame"),
    ),
    (
        "modulation/tremolo-harmonic/face.styx",
        include_bytes!("../factory/modulation/tremolo-harmonic/face.styx"),
    ),
    (
        "modulation/tremolo-stereo/face.frame",
        include_bytes!("../factory/modulation/tremolo-stereo/face.frame"),
    ),
    (
        "modulation/tremolo-stereo/face.styx",
        include_bytes!("../factory/modulation/tremolo-stereo/face.styx"),
    ),
    (
        "modulation/tremolo/face.frame",
        include_bytes!("../factory/modulation/tremolo/face.frame"),
    ),
    (
        "modulation/tremolo/face.styx",
        include_bytes!("../factory/modulation/tremolo/face.styx"),
    ),
    (
        "modulation/vibrato/face.frame",
        include_bytes!("../factory/modulation/vibrato/face.frame"),
    ),
    (
        "modulation/vibrato/face.styx",
        include_bytes!("../factory/modulation/vibrato/face.styx"),
    ),
    ("modulation/wah/face.frame", include_bytes!("../factory/modulation/wah/face.frame")),
    ("modulation/wah/face.styx", include_bytes!("../factory/modulation/wah/face.styx")),
    ("nam/pro/face.frame", include_bytes!("../factory/nam/pro/face.frame")),
    ("nam/pro/face.styx", include_bytes!("../factory/nam/pro/face.styx")),
    (
        "pitch/dive-bomb/face.frame",
        include_bytes!("../factory/pitch/dive-bomb/face.frame"),
    ),
    ("pitch/dive-bomb/face.styx", include_bytes!("../factory/pitch/dive-bomb/face.styx")),
    (
        "pitch/harmonizer/face.frame",
        include_bytes!("../factory/pitch/harmonizer/face.frame"),
    ),
    (
        "pitch/harmonizer/face.styx",
        include_bytes!("../factory/pitch/harmonizer/face.styx"),
    ),
    ("pitch/pro/face.frame", include_bytes!("../factory/pitch/pro/face.frame")),
    ("pitch/pro/face.styx", include_bytes!("../factory/pitch/pro/face.styx")),
    (
        "pitch/transpose/face.frame",
        include_bytes!("../factory/pitch/transpose/face.frame"),
    ),
    ("pitch/transpose/face.styx", include_bytes!("../factory/pitch/transpose/face.styx")),
    ("pitch/voices/face.frame", include_bytes!("../factory/pitch/voices/face.frame")),
    ("pitch/voices/face.styx", include_bytes!("../factory/pitch/voices/face.styx")),
    (
        "pitch-correction/pro/face.frame",
        include_bytes!("../factory/pitch-correction/pro/face.frame"),
    ),
    (
        "pitch-correction/pro/face.styx",
        include_bytes!("../factory/pitch-correction/pro/face.styx"),
    ),
    ("reverb/bloom/face.frame", include_bytes!("../factory/reverb/bloom/face.frame")),
    (
        "reverb/bloom/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/reverb/bloom/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "reverb/bloom/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/bloom/face.frame.assets/manifest.json"),
    ),
    ("reverb/bloom/face.styx", include_bytes!("../factory/reverb/bloom/face.styx")),
    ("reverb/chorale/face.frame", include_bytes!("../factory/reverb/chorale/face.frame")),
    (
        "reverb/chorale/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/reverb/chorale/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "reverb/chorale/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/chorale/face.frame.assets/manifest.json"),
    ),
    ("reverb/chorale/face.styx", include_bytes!("../factory/reverb/chorale/face.styx")),
    ("reverb/cloud/face.frame", include_bytes!("../factory/reverb/cloud/face.frame")),
    (
        "reverb/cloud/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/reverb/cloud/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "reverb/cloud/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/cloud/face.frame.assets/manifest.json"),
    ),
    ("reverb/cloud/face.styx", include_bytes!("../factory/reverb/cloud/face.styx")),
    (
        "reverb/convolution/face.frame",
        include_bytes!("../factory/reverb/convolution/face.frame"),
    ),
    (
        "reverb/convolution/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl",
        include_bytes!(
            "../factory/reverb/convolution/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl"
        ),
    ),
    (
        "reverb/convolution/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!(
            "../factory/reverb/convolution/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"
        ),
    ),
    (
        "reverb/convolution/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/convolution/face.frame.assets/manifest.json"),
    ),
    (
        "reverb/convolution/face.styx",
        include_bytes!("../factory/reverb/convolution/face.styx"),
    ),
    (
        "reverb/freeverb/face.frame",
        include_bytes!("../factory/reverb/freeverb/face.frame"),
    ),
    (
        "reverb/freeverb/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!(
            "../factory/reverb/freeverb/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"
        ),
    ),
    (
        "reverb/freeverb/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/freeverb/face.frame.assets/manifest.json"),
    ),
    ("reverb/freeverb/face.styx", include_bytes!("../factory/reverb/freeverb/face.styx")),
    ("reverb/hall/face.frame", include_bytes!("../factory/reverb/hall/face.frame")),
    (
        "reverb/hall/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/reverb/hall/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "reverb/hall/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/hall/face.frame.assets/manifest.json"),
    ),
    ("reverb/hall/face.styx", include_bytes!("../factory/reverb/hall/face.styx")),
    ("reverb/magneto/face.frame", include_bytes!("../factory/reverb/magneto/face.frame")),
    (
        "reverb/magneto/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/reverb/magneto/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "reverb/magneto/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/magneto/face.frame.assets/manifest.json"),
    ),
    ("reverb/magneto/face.styx", include_bytes!("../factory/reverb/magneto/face.styx")),
    (
        "reverb/nonlinear/face.frame",
        include_bytes!("../factory/reverb/nonlinear/face.frame"),
    ),
    (
        "reverb/nonlinear/face.styx",
        include_bytes!("../factory/reverb/nonlinear/face.styx"),
    ),
    ("reverb/plate/face.frame", include_bytes!("../factory/reverb/plate/face.frame")),
    (
        "reverb/plate/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl",
        include_bytes!("../factory/reverb/plate/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl"),
    ),
    (
        "reverb/plate/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/plate/face.frame.assets/manifest.json"),
    ),
    ("reverb/plate/face.styx", include_bytes!("../factory/reverb/plate/face.styx")),
    ("reverb/pro/face.frame", include_bytes!("../factory/reverb/pro/face.frame")),
    ("reverb/pro/face.styx", include_bytes!("../factory/reverb/pro/face.styx")),
    ("reverb/random/face.frame", include_bytes!("../factory/reverb/random/face.frame")),
    ("reverb/random/face.styx", include_bytes!("../factory/reverb/random/face.styx")),
    (
        "reverb/reflections/face.frame",
        include_bytes!("../factory/reverb/reflections/face.frame"),
    ),
    (
        "reverb/reflections/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl",
        include_bytes!(
            "../factory/reverb/reflections/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl"
        ),
    ),
    (
        "reverb/reflections/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!(
            "../factory/reverb/reflections/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"
        ),
    ),
    (
        "reverb/reflections/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/reflections/face.frame.assets/manifest.json"),
    ),
    (
        "reverb/reflections/face.styx",
        include_bytes!("../factory/reverb/reflections/face.styx"),
    ),
    ("reverb/room/face.frame", include_bytes!("../factory/reverb/room/face.frame")),
    (
        "reverb/room/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/reverb/room/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "reverb/room/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/room/face.frame.assets/manifest.json"),
    ),
    ("reverb/room/face.styx", include_bytes!("../factory/reverb/room/face.styx")),
    ("reverb/shimmer/face.frame", include_bytes!("../factory/reverb/shimmer/face.frame")),
    (
        "reverb/shimmer/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/reverb/shimmer/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "reverb/shimmer/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/shimmer/face.frame.assets/manifest.json"),
    ),
    ("reverb/shimmer/face.styx", include_bytes!("../factory/reverb/shimmer/face.styx")),
    ("reverb/spring/face.frame", include_bytes!("../factory/reverb/spring/face.frame")),
    (
        "reverb/spring/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl",
        include_bytes!("../factory/reverb/spring/face.frame.assets/c042165b79965182d605ed22af3c06537fa90d20c8a0635cd9fdc3f9bd2f2bfd.wgsl"),
    ),
    (
        "reverb/spring/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/spring/face.frame.assets/manifest.json"),
    ),
    ("reverb/spring/face.styx", include_bytes!("../factory/reverb/spring/face.styx")),
    ("reverb/swell/face.frame", include_bytes!("../factory/reverb/swell/face.frame")),
    (
        "reverb/swell/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/reverb/swell/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "reverb/swell/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/swell/face.frame.assets/manifest.json"),
    ),
    ("reverb/swell/face.styx", include_bytes!("../factory/reverb/swell/face.styx")),
    ("reverb/velvet/face.frame", include_bytes!("../factory/reverb/velvet/face.frame")),
    (
        "reverb/velvet/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl",
        include_bytes!("../factory/reverb/velvet/face.frame.assets/f0d52c2f97abf8af7d0a0f182a071cf8f9edc91f74a4e7535bef91996296917c.wgsl"),
    ),
    (
        "reverb/velvet/face.frame.assets/manifest.json",
        include_bytes!("../factory/reverb/velvet/face.frame.assets/manifest.json"),
    ),
    ("reverb/velvet/face.styx", include_bytes!("../factory/reverb/velvet/face.styx")),
    ("saturation/pro/face.frame", include_bytes!("../factory/saturation/pro/face.frame")),
    ("saturation/pro/face.styx", include_bytes!("../factory/saturation/pro/face.styx")),
    ("transient/pro/face.frame", include_bytes!("../factory/transient/pro/face.frame")),
    (
        "transient/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/transient/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "transient/pro/face.frame.assets/manifest.json",
        include_bytes!("../factory/transient/pro/face.frame.assets/manifest.json"),
    ),
    ("transient/pro/face.styx", include_bytes!("../factory/transient/pro/face.styx")),
    ("transient/pro/strip.frame", include_bytes!("../factory/transient/pro/strip.frame")),
    (
        "transient/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/transient/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "transient/pro/strip.frame.assets/manifest.json",
        include_bytes!("../factory/transient/pro/strip.frame.assets/manifest.json"),
    ),
    (
        "transient/pro/tablet.frame",
        include_bytes!("../factory/transient/pro/tablet.frame"),
    ),
    (
        "transient/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf",
        include_bytes!("../factory/transient/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"),
    ),
    (
        "transient/pro/tablet.frame.assets/manifest.json",
        include_bytes!("../factory/transient/pro/tablet.frame.assets/manifest.json"),
    ),
    (
        "bass-enhancer/pro/face.frame",
        include_bytes!("../factory/bass-enhancer/pro/face.frame"),
    ),
    (
        "bass-enhancer/pro/face.styx",
        include_bytes!("../factory/bass-enhancer/pro/face.styx"),
    ),
    ("unison/doubler/face.frame", include_bytes!("../factory/unison/doubler/face.frame")),
    ("unison/doubler/face.styx", include_bytes!("../factory/unison/doubler/face.styx")),
    ("unison/pro/face.frame", include_bytes!("../factory/unison/pro/face.frame")),
    ("unison/pro/face.styx", include_bytes!("../factory/unison/pro/face.styx")),
];

/// The factory folder to read: `SOURCE` when it is there (a development
/// build on its own machine), else `FILES` unpacked into `cache` under
/// this build's version (written once; a later build writes its own).
///
/// # Errors
/// A cache folder that can't be written.
pub fn folder(cache: &Path) -> Result<PathBuf, String> {
    let source = PathBuf::from(SOURCE);
    if source.is_dir() {
        return Ok(source);
    }
    let at = cache.join(format!("faces-factory-{}", env!("CARGO_PKG_VERSION")));
    for (path, bytes) in FILES {
        let file = at.join(path);
        if std::fs::read(&file).is_ok_and(|on_disk| on_disk == *bytes) {
            continue;
        }
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(at)
}

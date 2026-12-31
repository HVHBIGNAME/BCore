//! Legacy identity re-exported by the generated 26.2 registry. The server
//! selects its wire and storage versions independently in `bcore-protocol`.

/// Protocol version for Minecraft Java Edition 26.2.
pub const PROTOCOL_VERSION: i32 = 776;

/// Human-readable version of the legacy registry.
pub const MC_VERSION: &str = "26.2";

/// Data version (`version.json` `world_version`).
/// Verified against the official 26.2 server's `version.json`.
pub const DATA_VERSION: i32 = 4903;

/// Server implementation name reported in status.
pub const IMPLEMENTATION_NAME: &str = "BCore";

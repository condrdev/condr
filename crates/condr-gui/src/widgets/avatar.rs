//! What an avatar shows of a name: its colour, kept across renames, and its initial. A
//! Workspace's in the sidebar and a Team's on Experts.

use gpui_kit::*;

/// Identity palette: muted fills that all land in one contrast band under a
/// white letter, so a Workspace's color identifies it without ranking it. The order
/// is load-bearing: the hash indexes into it.
const IDENTITY_COLORS: [u32; 10] = [
    0x7a6aa8, // violet
    0x3d7ea6, // sky
    0x388068, // emerald
    0xa4673a, // orange
    0xb05c80, // pink
    0x6a70b8, // indigo
    0x368080, // teal
    0xb06260, // red
    0x8f7838, // amber
    0x5179b0, // blue
];

/// A stable color for `key`. `DefaultHasher::new()` is deterministic within one Rust
/// release; a toolchain upgrade may recolor Workspaces once, which is fine.
pub(crate) fn identity_color(key: &str) -> Hsla {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::hash::DefaultHasher::new();
    key.hash(&mut hasher);
    rgb(IDENTITY_COLORS[hasher.finish() as usize % IDENTITY_COLORS.len()]).into()
}

/// The letter on a Workspace avatar: the first character of the name, upper-cased.
pub(crate) fn avatar_initial(name: &str) -> SharedString {
    name.trim()
        .chars()
        .next()
        .map(|character| character.to_uppercase().collect::<String>())
        .unwrap_or_default()
        .into()
}

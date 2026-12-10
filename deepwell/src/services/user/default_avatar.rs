/*
 * services/user/default_avatar.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultAvatarPalette {
    pub background: &'static str,
    pub foreground: &'static str,
}

pub const DEFAULT_AVATAR_PALETTES: &[DefaultAvatarPalette] = &[
    DefaultAvatarPalette {
        background: "#dbeafe",
        foreground: "#1d4ed8",
    },
    DefaultAvatarPalette {
        background: "#dcfce7",
        foreground: "#15803d",
    },
    DefaultAvatarPalette {
        background: "#fef3c7",
        foreground: "#b45309",
    },
    DefaultAvatarPalette {
        background: "#fce7f3",
        foreground: "#be185d",
    },
    DefaultAvatarPalette {
        background: "#ede9fe",
        foreground: "#6d28d9",
    },
    DefaultAvatarPalette {
        background: "#cffafe",
        foreground: "#0e7490",
    },
    DefaultAvatarPalette {
        background: "#ffedd5",
        foreground: "#c2410c",
    },
    DefaultAvatarPalette {
        background: "#e2e8f0",
        foreground: "#334155",
    },
];

pub fn default_avatar_palette(seed: &str) -> DefaultAvatarPalette {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in seed.trim().to_ascii_lowercase().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let index = (hash as usize) % DEFAULT_AVATAR_PALETTES.len();
    DEFAULT_AVATAR_PALETTES[index]
}

pub fn render_default_avatar_svg(seed: &str, size: u32) -> String {
    let palette = default_avatar_palette(seed);
    let clamped_size = size.clamp(16, 512);
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{clamped_size}" height="{clamped_size}" viewBox="0 0 64 64" role="img" aria-label="Default user avatar"><rect width="64" height="64" rx="8" fill="{bg}"/><circle cx="32" cy="24" r="11" fill="{fg}"/><path d="M14 54c0-10 8-16 18-16s18 6 18 16v2H14v-2z" fill="{fg}"/></svg>"##,
        bg = palette.background,
        fg = palette.foreground,
    )
}

pub fn default_avatar_data_uri(seed: &str, size: u32) -> String {
    let svg = render_default_avatar_svg(seed, size);
    let encoded = data_encoding::BASE64.encode(svg.as_bytes());
    format!("data:image/svg+xml;base64,{encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_avatar_palette_is_deterministic_and_case_insensitive() {
        let a = default_avatar_palette("Alice");
        let b = default_avatar_palette("  alice  ");
        assert_eq!(a, b);
    }

    #[test]
    fn default_avatar_svg_renders_colored_bust_and_clamps_size() {
        let svg = render_default_avatar_svg("alice", 48);
        assert!(svg.contains("<svg"));
        assert!(svg.contains("width=\"48\""));
        assert!(svg.contains("<circle cx=\"32\" cy=\"24\" r=\"11\""));
        assert!(svg.contains("<path d=\"M14 54"));
        assert!(!svg.contains("a16.png"));

        let small = render_default_avatar_svg("alice", 4);
        assert!(small.contains("width=\"16\""));
    }

    #[test]
    fn default_avatar_data_uri_round_trips_base64_svg() {
        let uri = default_avatar_data_uri("bob", 32);
        let b64 = uri
            .strip_prefix("data:image/svg+xml;base64,")
            .expect("svg data uri prefix");
        let decoded =
            String::from_utf8(data_encoding::BASE64.decode(b64.as_bytes()).unwrap())
                .unwrap();
        assert!(decoded.contains("viewBox=\"0 0 64 64\""));
    }
}

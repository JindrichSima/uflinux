//! Shared by Settings and the Pila package. No toolkit or compositor dependencies.
use serde::{Deserialize, Serialize};

/// Marks a message for the message extractor. Settings looks these sentences up in its
/// catalogue before showing them; Pila has no catalogues, so the call is a no-op there.
/// `po/settings/Makefile` extracts this file with `-kmark`.
const fn mark(s: &str) -> &str {
    s
}

pub const UNIT: i32 = 12000;
pub const MAX_LAYOUTS: usize = 24;
pub const MAX_TILES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
impl Tile {
    pub const FULL: Self = Self {
        left: 0,
        top: 0,
        right: UNIT,
        bottom: UNIT,
    };
    pub fn split(self, ratio: i32) -> (Self, Self) {
        if ratio > 0 {
            let at = self.left + (self.right - self.left) * ratio / UNIT;
            (Self { right: at, ..self }, Self { left: at, ..self })
        } else {
            let at = self.top + (self.bottom - self.top) * (-ratio) / UNIT;
            (Self { bottom: at, ..self }, Self { top: at, ..self })
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub name: String,
    pub visible: bool,
    pub preset: bool,
    /// Preorder binary tree. Zero is a leaf. Positive ratios divide left/right,
    /// negative ratios top/bottom. UNIT is divisible by 2, 3, 4 and 5.
    pub splits: Vec<i32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub tile: Tile,
    pub parent: Option<usize>,
    /// Exclusive end of this subtree, for merging.
    pub end: usize,
}

impl Layout {
    pub fn nodes(&self) -> Result<Vec<Node>, String> {
        fn visit(
            values: &[i32],
            out: &mut Vec<Node>,
            tile: Tile,
            parent: Option<usize>,
        ) -> Result<(), String> {
            let i = out.len();
            let &ratio = values.get(i).ok_or(mark("Incomplete split"))?;
            if tile.right - tile.left < UNIT / 10 || tile.bottom - tile.top < UNIT / 10 {
                return Err(mark("Each tile needs at least 10% of the width and height").into());
            }
            out.push(Node {
                tile,
                parent,
                end: i + 1,
            });
            if ratio != 0 {
                if !(-UNIT..=UNIT).contains(&ratio) {
                    return Err(mark("Invalid split ratio").into());
                }
                let (a, b) = tile.split(ratio);
                visit(values, out, a, Some(i))?;
                visit(values, out, b, Some(i))?;
                out[i].end = out.len();
            }
            Ok(())
        }
        if self.splits.len() > 2 * MAX_TILES - 1 {
            return Err(mark("A layout can have up to 12 tiles").into());
        }
        let mut nodes = Vec::with_capacity(self.splits.len());
        visit(&self.splits, &mut nodes, Tile::FULL, None)?;
        if nodes.len() != self.splits.len() {
            return Err(mark("Unexpected extra tiles").into());
        }
        Ok(nodes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tiling {
    pub enabled: bool,
    pub indicator: bool,
    pub preview: bool,
    pub shortcut: bool,
    pub sensitivity: u8,
    pub layouts: Vec<Layout>,
}

impl Default for Tiling {
    fn default() -> Self {
        let half = UNIT / 2;
        let third = UNIT / 3;
        let layouts = [
            (mark("Halves"), vec![half, 0, 0]),
            (mark("Wide left"), vec![2 * third, 0, 0]),
            (mark("Wide right"), vec![third, 0, 0]),
            (mark("Thirds"), vec![third, 0, half, 0, 0]),
            (mark("Focus"), vec![UNIT / 4, 0, 2 * third, 0, 0]),
            (mark("Quarters"), vec![half, -half, 0, 0, -half, 0, 0]),
            (mark("Stacked right"), vec![half, 0, -half, 0, 0]),
            (mark("Stacked left"), vec![half, -half, 0, 0, 0]),
        ]
        .into_iter()
        .map(|(name, splits)| Layout {
            name: name.into(),
            visible: true,
            preset: true,
            splits,
        })
        .collect();
        Self {
            enabled: true,
            indicator: true,
            preview: true,
            shortcut: true,
            sensitivity: 1,
            layouts,
        }
    }
}
impl Tiling {
    pub fn validate(&self) -> Result<(), String> {
        if self.sensitivity > 2 {
            return Err(mark("Invalid activation sensitivity").into());
        }
        if self.layouts.len() > MAX_LAYOUTS {
            return Err(mark("Up to 24 layouts are supported").into());
        }
        if !self.layouts.iter().any(|l| l.visible) {
            return Err(mark("Keep at least one layout visible").into());
        }
        let presets = Self::default().layouts;
        for (i, l) in self.layouts.iter().enumerate() {
            if l.name.trim() != l.name
                || l.name.is_empty()
                || l.name.chars().count() > 48
                || l.name.chars().any(char::is_control)
            {
                return Err(mark("Use a layout name of 1–48 characters").into());
            }
            if self.layouts[..i]
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(&l.name))
            {
                return Err(mark("Choose a different layout name").into());
            }
            if l.preset
                && !presets
                    .iter()
                    .any(|p| p.name == l.name && p.splits == l.splits)
            {
                return Err(mark("Duplicate a preset to edit it").into());
            }
            if l.nodes()?.len() < 3 {
                return Err(mark("Split the layout into at least two tiles").into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_cover_exactly_one_output() {
        let t = Tiling::default();
        t.validate().unwrap();
        for l in t.layouts {
            let nodes = l.nodes().unwrap();
            let mut area = 0;
            for (i, n) in nodes.iter().enumerate() {
                if l.splits[i] == 0 {
                    let r = n.tile;
                    area += (r.right - r.left) * (r.bottom - r.top);
                    assert!(nodes[n.parent.unwrap()].end > i);
                }
            }
            assert_eq!(area, UNIT * UNIT);
        }
    }
    #[test]
    fn reject_invalid_trees() {
        for splits in [
            vec![],
            vec![0],
            vec![6000, 0],
            vec![0, 0],
            vec![1, 0, 0],
            vec![i32::MIN, 0, 0],
            vec![0; 25],
        ] {
            let mut t = Tiling::default();
            t.layouts[0].preset = false;
            t.layouts[0].splits = splits;
            assert!(t.validate().is_err());
        }
    }
}

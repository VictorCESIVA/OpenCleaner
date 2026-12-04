//! Pure squarified-treemap layout and keyboard navigation.
//! Ports of `TreemapLayout.cs` and `TreemapNavigator.cs`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreemapInput {
    pub key: String,
    pub value: i64,
}

impl TreemapInput {
    pub fn new(key: impl Into<String>, value: i64) -> Self {
        Self {
            key: key.into(),
            value,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreemapTile {
    pub key: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl TreemapTile {
    pub fn area(&self) -> f64 {
        self.width * self.height
    }
    pub fn right(&self) -> f64 {
        self.x + self.width
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TreemapDirection {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TreemapBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl TreemapBounds {
    pub fn center_x(&self) -> f64 {
        self.x + self.width / 2.0
    }
    pub fn center_y(&self) -> f64 {
        self.y + self.height / 2.0
    }
}

impl From<&TreemapTile> for TreemapBounds {
    fn from(tile: &TreemapTile) -> Self {
        Self {
            x: tile.x,
            y: tile.y,
            width: tile.width,
            height: tile.height,
        }
    }
}

/// Namespace mirroring the C# static `TreemapLayout` class.
pub struct TreemapLayout;

impl TreemapLayout {
    pub fn squarify(
        items: &[TreemapInput],
        width: f64,
        height: f64,
        spacing: f64,
    ) -> Vec<TreemapTile> {
        squarify(items, width, height, spacing)
    }
}

/// Transforms values into tiles that fill the surface exactly, favouring
/// near-square proportions.
pub fn squarify(items: &[TreemapInput], width: f64, height: f64, spacing: f64) -> Vec<TreemapTile> {
    if items.is_empty() || width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }

    let mut values: Vec<&TreemapInput> = items.iter().filter(|item| item.value > 0).collect();
    if values.is_empty() {
        return Vec::new();
    }
    values.sort_by(|a, b| b.value.cmp(&a.value).then_with(|| a.key.cmp(&b.key)));

    let total: f64 = values.iter().map(|item| item.value as f64).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let scale = width * height / total;
    let areas: Vec<(&str, f64)> = values
        .iter()
        .map(|item| (item.key.as_str(), item.value as f64 * scale))
        .collect();

    let mut tiles = Vec::with_capacity(areas.len());
    let (mut free_x, mut free_y) = (0.0, 0.0);
    let (mut free_width, mut free_height) = (width, height);
    let mut index = 0usize;

    while index < areas.len() && free_width > 0.0 && free_height > 0.0 {
        let short_side = free_width.min(free_height);
        let mut row: Vec<(&str, f64)> = Vec::new();
        let mut row_area = 0.0;
        let mut best_worst = f64::INFINITY;

        while index < areas.len() {
            let candidate = areas[index].1;
            let candidate_row_area = row_area + candidate;
            let worst = worst_ratio(&row, candidate, candidate_row_area, short_side);
            if !row.is_empty() && worst > best_worst + 1e-12 {
                break;
            }
            row.push(areas[index]);
            row_area = candidate_row_area;
            best_worst = worst;
            index += 1;
        }

        if row.is_empty() {
            break;
        }
        if free_width >= free_height {
            let thickness = row_area / free_height;
            if thickness <= 0.0 {
                break;
            }
            let mut y = free_y;
            for (key, area) in &row {
                let item_height = (area / thickness).min(free_y + free_height - y);
                add_tile(
                    &mut tiles,
                    key,
                    free_x,
                    y,
                    thickness,
                    item_height,
                    width,
                    height,
                );
                y += item_height;
            }
            free_x += thickness;
            free_width -= thickness;
        } else {
            let thickness = row_area / free_width;
            if thickness <= 0.0 {
                break;
            }
            let mut x = free_x;
            for (key, area) in &row {
                let item_width = (area / thickness).min(free_x + free_width - x);
                add_tile(
                    &mut tiles, key, x, free_y, item_width, thickness, width, height,
                );
                x += item_width;
            }
            free_y += thickness;
            free_height -= thickness;
        }
        free_width = free_width.max(0.0);
        free_height = free_height.max(0.0);
    }

    if spacing <= 0.0 {
        return tiles;
    }
    let margin = spacing / 2.0;
    tiles
        .into_iter()
        .map(|tile| inset(tile, margin, width, height))
        .collect()
}

fn worst_ratio(row: &[(&str, f64)], candidate: f64, sum: f64, side: f64) -> f64 {
    let mut min = candidate;
    let mut max = candidate;
    for (_, area) in row {
        if *area < min {
            min = *area;
        }
        if *area > max {
            max = *area;
        }
    }
    if min <= 0.0 || sum <= 0.0 {
        return f64::INFINITY;
    }
    let side_squared = side * side;
    let sum_squared = sum * sum;
    (side_squared * max / sum_squared).max(sum_squared / (side_squared * min))
}

#[allow(clippy::too_many_arguments)]
fn add_tile(
    tiles: &mut Vec<TreemapTile>,
    key: &str,
    mut x: f64,
    mut y: f64,
    mut width: f64,
    mut height: f64,
    total_width: f64,
    total_height: f64,
) {
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    if x < 0.0 {
        width += x;
        x = 0.0;
    }
    if y < 0.0 {
        height += y;
        y = 0.0;
    }
    if x > total_width || y > total_height {
        return;
    }
    width = width.min(total_width - x);
    height = height.min(total_height - y);
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    tiles.push(TreemapTile {
        key: key.to_owned(),
        x,
        y,
        width,
        height,
    });
}

fn inset(tile: TreemapTile, margin: f64, total_width: f64, total_height: f64) -> TreemapTile {
    let x = (tile.x + margin).min(total_width);
    let y = (tile.y + margin).min(total_height);
    let width = (tile.width - margin * 2.0).min(total_width - x).max(0.0);
    let height = (tile.height - margin * 2.0).min(total_height - y).max(0.0);
    TreemapTile {
        key: tile.key,
        x,
        y,
        width,
        height,
    }
}

/// Namespace mirroring the C# static `TreemapNavigator` class.
pub struct TreemapNavigator;

impl TreemapNavigator {
    /// Keyboard navigation between tiles. `move` is a Rust keyword, hence
    /// `move_tile`; the `r#move` alias below keeps the original name usable.
    pub fn move_tile(tiles: &[TreemapBounds], current: i32, direction: TreemapDirection) -> i32 {
        move_tile(tiles, current, direction)
    }

    pub fn r#move(tiles: &[TreemapBounds], current: i32, direction: TreemapDirection) -> i32 {
        move_tile(tiles, current, direction)
    }
}

const AXIS_EPSILON: f64 = 0.5;

/// Prefers the requested axis, then distance, and never leaves the map.
pub fn move_tile(tiles: &[TreemapBounds], current: i32, direction: TreemapDirection) -> i32 {
    if tiles.is_empty() {
        return -1;
    }
    if current < 0 || current as usize >= tiles.len() {
        return 0;
    }

    let origin = tiles[current as usize];
    let mut best_index = current;
    let mut best_score = f64::MAX;
    for (index, candidate) in tiles.iter().enumerate() {
        if index as i32 == current {
            continue;
        }
        let dx = candidate.center_x() - origin.center_x();
        let dy = candidate.center_y() - origin.center_y();
        let in_direction = match direction {
            TreemapDirection::Left => dx < -AXIS_EPSILON,
            TreemapDirection::Right => dx > AXIS_EPSILON,
            TreemapDirection::Up => dy < -AXIS_EPSILON,
            TreemapDirection::Down => dy > AXIS_EPSILON,
        };
        if !in_direction {
            continue;
        }
        let horizontal = matches!(direction, TreemapDirection::Left | TreemapDirection::Right);
        let primary = if horizontal { dx } else { dy }.abs();
        let secondary = if horizontal { dy } else { dx }.abs();
        let score = primary + secondary * 2.0;
        if score < best_score {
            best_score = score;
            best_index = index as i32;
        }
    }
    best_index
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(values: &[(&str, i64)]) -> Vec<TreemapInput> {
        values
            .iter()
            .map(|(k, v)| TreemapInput::new(*k, *v))
            .collect()
    }

    #[test]
    fn squarify_filters_non_positive_and_sorts_descending() {
        let tiles = squarify(
            &items(&[
                ("small", 1),
                ("big", 8),
                ("zero", 0),
                ("neg", -4),
                ("mid", 4),
            ]),
            100.0,
            50.0,
            0.0,
        );
        assert_eq!(tiles.len(), 3);
        assert_eq!(tiles[0].key, "big");
        assert_eq!(tiles[1].key, "mid");
        assert_eq!(tiles[2].key, "small");
        let total: f64 = tiles.iter().map(|t| t.area()).sum();
        assert!((total - 5000.0).abs() < 1e-6, "total area {total}");
    }

    #[test]
    fn squarify_tiles_stay_inside_bounds_and_do_not_overlap() {
        let tiles = squarify(
            &items(&[("a", 50), ("b", 30), ("c", 20), ("d", 10)]),
            80.0,
            40.0,
            4.0,
        );
        assert_eq!(tiles.len(), 4);
        for tile in &tiles {
            assert!(tile.x >= 0.0 && tile.y >= 0.0);
            assert!(tile.right() <= 80.0 + 1e-9);
            assert!(tile.bottom() <= 40.0 + 1e-9);
            assert!(tile.width >= 0.0 && tile.height >= 0.0);
        }
        for i in 0..tiles.len() {
            for j in (i + 1)..tiles.len() {
                let (a, b) = (&tiles[i], &tiles[j]);
                let overlap_x = a.x < b.right() && b.x < a.right();
                let overlap_y = a.y < b.bottom() && b.y < a.bottom();
                assert!(!(overlap_x && overlap_y), "tiles {i} and {j} overlap");
            }
        }
    }

    #[test]
    fn squarify_rejects_invalid_surface() {
        assert!(squarify(&items(&[("a", 1)]), 0.0, 10.0, 0.0).is_empty());
        assert!(squarify(&[], 10.0, 10.0, 0.0).is_empty());
    }

    fn bounds(x: f64, y: f64, w: f64, h: f64) -> TreemapBounds {
        TreemapBounds {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn navigation_prefers_primary_axis_and_penalizes_secondary() {
        // origin center = (10,10); right candidates: (20,12) and (25,10).
        // First score = 10 + 2*2 = 14, second = 15 + 0 = 15 -> first wins.
        let tiles = [
            bounds(0.0, 0.0, 20.0, 20.0),
            bounds(15.0, 8.0, 10.0, 8.0),
            bounds(20.0, 0.0, 10.0, 20.0),
        ];
        assert_eq!(move_tile(&tiles, 0, TreemapDirection::Right), 1);
        assert_eq!(
            TreemapNavigator::r#move(&tiles, 0, TreemapDirection::Right),
            1
        );
    }

    #[test]
    fn navigation_respects_direction_and_out_of_range() {
        let tiles = [bounds(0.0, 0.0, 10.0, 10.0), bounds(20.0, 0.0, 10.0, 10.0)];
        assert_eq!(move_tile(&tiles, 0, TreemapDirection::Left), 0);
        assert_eq!(move_tile(&tiles, 0, TreemapDirection::Right), 1);
        assert_eq!(move_tile(&tiles, 0, TreemapDirection::Up), 0);
        assert_eq!(move_tile(&tiles, 0, TreemapDirection::Down), 0);
        assert_eq!(move_tile(&tiles, 99, TreemapDirection::Right), 0);
        assert_eq!(move_tile(&[], 0, TreemapDirection::Right), -1);
    }
}

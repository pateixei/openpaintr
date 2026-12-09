//! Tile coordinates: input reads may reach the halo; output writes stay inside the tile.

use openpdnr_plugin_sdk::{
    TileMut, TileView,
    wit::{SourceBlock, SourceRect, TileRegion},
};

fn region(out_x: u32, out_y: u32, out_w: u32, out_h: u32, halo: u32) -> TileRegion {
    TileRegion {
        out_x,
        out_y,
        out_w,
        out_h,
        halo,
    }
}

/// A 3 × 2 output with a halo of 1: a 5 × 4 input where pixel `i` has red = i.
fn input() -> Vec<u8> {
    (0..20u8).flat_map(|i| [i, 0, 0, 255]).collect()
}

#[test]
fn reads_inside_the_halo_use_output_relative_coordinates() {
    let pixels = input();
    let tile = TileView::from_wit(region(10, 20, 3, 2, 1), &pixels).expect("valid tile");
    assert_eq!((tile.origin_x(), tile.origin_y()), (10, 20));
    assert_eq!((tile.width(), tile.height(), tile.halo()), (3, 2, 1));

    // (0, 0) is the first output pixel: input row 1, column 1, index 6.
    assert_eq!(tile.rgba8(0, 0)[0], 6);
    // The halo corners: (-1, -1) is index 0, and (3, 2) is index 19.
    assert_eq!(tile.rgba8(-1, -1)[0], 0);
    assert_eq!(tile.rgba8(3, 2)[0], 19);
}

#[test]
#[should_panic(expected = "outside the tile and its halo")]
fn a_read_past_the_halo_panics() {
    let pixels = input();
    let tile = TileView::from_wit(region(0, 0, 3, 2, 1), &pixels).expect("valid tile");
    let _ = tile.rgba8(4, 0);
}

#[test]
fn an_input_of_the_wrong_size_is_refused() {
    let pixels = vec![0u8; 8];
    let err = TileView::from_wit(region(0, 0, 3, 2, 1), &pixels).expect_err("wrong size");
    assert!(err.contains("expected 80 input bytes"), "{err}");
}

#[test]
fn writes_land_at_their_output_coordinates() {
    let mut out = TileMut::new(4, 8, 3, 2);
    out.set_rgba8(2, 1, [1, 2, 3, 4]);
    assert_eq!((out.origin_x(), out.origin_y()), (4, 8));
    let bytes = out.into_bytes();
    assert_eq!(bytes.len(), 3 * 2 * 4);
    let index = (1 * 3 + 2) * 4;
    assert_eq!(&bytes[index..index + 4], &[1, 2, 3, 4]);
}

#[test]
#[should_panic(expected = "outside the 3×2 output")]
fn a_write_outside_the_tile_panics() {
    let mut out = TileMut::new(0, 0, 3, 2);
    out.set_rgba8(3, 0, [0, 0, 0, 0]);
}

#[test]
fn source_lookup_uses_document_coordinates_and_first_matching_block() {
    let pixels = input();
    let block_a = SourceBlock {
        rect: SourceRect {
            x: -2,
            y: 10,
            w: 3,
            h: 2,
        },
        pixels: vec![
            1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, // row 10: x = -2, -1, 0
            4, 0, 0, 255, 5, 0, 0, 255, 6, 0, 0, 255, // row 11: x = -2, -1, 0
        ],
    };
    let block_b = SourceBlock {
        rect: SourceRect {
            x: 0,
            y: 11,
            w: 2,
            h: 1,
        },
        pixels: vec![99, 0, 0, 255, 100, 0, 0, 255],
    };
    let blocks = [block_a, block_b];
    let tile = TileView::from_wit_with_sources(region(0, 0, 3, 2, 1), &pixels, &blocks)
        .expect("valid tile with sources");

    assert_eq!(tile.source(-2, 10), Some([1, 0, 0, 255]));
    assert_eq!(tile.source(-1, 11), Some([5, 0, 0, 255]));
    // Overlapping coordinate (0, 11) comes from the first block.
    assert_eq!(tile.source(0, 11), Some([6, 0, 0, 255]));
    assert_eq!(tile.source(1, 11), Some([100, 0, 0, 255]));
    assert_eq!(tile.source(2, 11), None);
    assert_eq!(tile.source(-3, 10), None);
}

#[test]
fn source_block_of_the_wrong_size_is_refused() {
    let pixels = input();
    let bad = [SourceBlock {
        rect: SourceRect {
            x: 0,
            y: 0,
            w: 2,
            h: 2,
        },
        pixels: vec![0u8; 12],
    }];
    let err = TileView::from_wit_with_sources(region(0, 0, 3, 2, 1), &pixels, &bad)
        .expect_err("wrong block size");
    assert!(err.contains("expected 16 source block bytes"), "{err}");
}

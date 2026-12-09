//! Merging declared source rectangles within the host rectangle limit.

use openpdnr_plugin_sdk::{SourceRect, merge_rects};

#[test]
fn merge_rects_keeps_list_unchanged_within_limit() {
    let original = vec![
        SourceRect::new(0, 0, 10, 10),
        SourceRect::new(20, 20, 10, 10),
    ];
    let mut rects = original.clone();
    merge_rects(&mut rects, 2);
    assert_eq!(rects, original);
    merge_rects(&mut rects, 5);
    assert_eq!(rects, original);
}

#[test]
fn merge_rects_clears_when_max_count_is_zero() {
    let mut rects = vec![SourceRect::new(0, 0, 10, 10)];
    merge_rects(&mut rects, 0);
    assert!(rects.is_empty());
}

#[test]
fn merge_rects_merges_closest_pair_first_and_preserves_coverage() {
    let a = SourceRect::new(0, 0, 10, 10);
    let b = SourceRect::new(12, 0, 10, 10); // gap 2 from a
    let far = SourceRect::new(100, 100, 10, 10);
    let mut rects = vec![a, far, b];

    merge_rects(&mut rects, 2);
    assert_eq!(rects.len(), 2);
    assert!(rects.contains(&SourceRect::new(0, 0, 22, 10)));
    assert!(rects.contains(&far));

    // Every original pixel remains covered by at least one merged rectangle.
    for rect in [a, b, far] {
        for y in rect.y..rect.y + rect.height as i32 {
            for x in rect.x..rect.x + rect.width as i32 {
                assert!(rects.iter().any(|merged| merged.contains(x, y)));
            }
        }
    }
}

#[test]
fn merge_rects_merges_overlapping_pairs_before_distant_ones() {
    let a = SourceRect::new(-5, -5, 10, 10);
    let b = SourceRect::new(0, 0, 10, 10); // overlaps a (gap 0)
    let c = SourceRect::new(20, 20, 4, 4);
    let mut rects = vec![c, a, b];

    merge_rects(&mut rects, 2);
    assert_eq!(rects, vec![c, SourceRect::new(-5, -5, 15, 15)]);
}

#[test]
fn merge_rects_down_to_one_produces_overall_bounds() {
    let mut rects = vec![
        SourceRect::new(-10, 5, 4, 3),
        SourceRect::new(20, -2, 6, 8),
        SourceRect::new(0, 0, 5, 5),
    ];
    merge_rects(&mut rects, 1);
    assert_eq!(rects, vec![SourceRect::new(-10, -2, 36, 10)]);
}

#[test]
fn merge_rects_handles_many_rectangles_quickly_and_keeps_coverage() {
    // One 2 × 2 sample per output pixel of a 128 × 128 piece, scattered as
    // an inverse mapping would scatter them: 16,384 rectangles.
    let mut rects: Vec<SourceRect> = (0..128 * 128)
        .map(|i| SourceRect::new((i * 37) % 4000, (i * 91) % 3000, 2, 2))
        .collect();
    let original = rects.clone();
    merge_rects(&mut rects, 4096);
    assert!(rects.len() <= 4096);
    for rect in original {
        assert!(
            rects
                .iter()
                .any(|merged| merged.contains(rect.x, rect.y)
                    && merged.contains(rect.x + 1, rect.y + 1)),
            "a rectangle lost its coverage: {rect:?}"
        );
    }
}

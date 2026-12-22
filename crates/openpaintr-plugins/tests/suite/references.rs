use crate::reference;

use std::collections::BTreeSet;

use openpaintr_core::Pixel;

#[test]
fn index_has_795_cases_and_covers_expected_effects() {
    let cases = reference::cases();
    assert_eq!(cases.len(), 795);

    let covered: BTreeSet<&str> = cases
        .iter()
        .map(|case| {
            case.effect
                .split_once(" > ")
                .unwrap_or_else(|| panic!("missing menu separator in effect {:?}", case.effect))
                .1
        })
        .collect();

    let expected = BTreeSet::from([
        "Add Noise",
        "Bokeh Blur",
        "Bulge",
        "Dents",
        "Drop Shadow",
        "Edge Detect",
        "Emboss",
        "Fragment Blur",
        "Frosted Glass",
        "Gaussian Blur",
        "Glow",
        "Halftone",
        "Ink Sketch",
        "Julia Fractal",
        "Mandelbrot Fractal",
        "Median Blur",
        "Morphology",
        "Mosaic",
        "Motion Blur",
        "Oil Painting",
        "Ordered Dither",
        "Outline",
        "Pencil Sketch",
        "Pixelate",
        "Polar Inversion",
        "Quantize / Dither",
        "Radial Blur",
        "Red Eye Removal",
        "Reduce Noise",
        "Relief",
        "Sharpen",
        "Sketch Blur",
        "Soften Portrait",
        "Spherize",
        "Square Blur",
        "Straighten",
        "Surface Blur",
        "Tile Reflection",
        "Twist",
        "Vignette",
        "Waves",
        "Zoom Blur",
    ]);
    assert_eq!(covered, expected);

    for case in &cases {
        assert!(case.test > 0);
        assert!(!case.parameters.is_empty());
    }
    assert_eq!(cases[0].test, 1);
    assert_eq!(
        cases[0].parameters,
        vec![
            ("Radius".to_owned(), "2".to_owned()),
            ("Gamma Boost".to_owned(), "0".to_owned()),
            ("Quality".to_owned(), "3".to_owned()),
        ]
    );
}

#[test]
fn every_case_input_and_expected_decode_with_matching_sizes() {
    let cases = reference::cases();
    for case in &cases {
        let (in_size, in_pixels) = reference::input(case);
        let (out_size, out_pixels) = reference::expected(case);
        assert_eq!(
            in_size, out_size,
            "test {} ({}) size mismatch: input {:?}, output {:?}",
            case.test, case.output, in_size, out_size
        );
        assert_eq!(
            in_pixels.len(),
            (in_size.0 as usize) * (in_size.1 as usize),
            "test {} input pixel count mismatch",
            case.test
        );
        assert_eq!(
            out_pixels.len(),
            in_pixels.len(),
            "test {} output pixel count mismatch",
            case.test
        );
    }
}

#[test]
fn difference_of_image_with_itself_is_zero() {
    let cases = reference::cases();
    let (_, pixels) = reference::input(&cases[0]);
    let diff = reference::difference(&pixels, &pixels);
    assert_eq!(diff.max, [0; 4]);
    assert_eq!(diff.mean, [0.0; 4]);
    assert_eq!(diff.differing, 0);
    assert!(diff.within(0, 0.0));
}

#[test]
fn difference_of_known_vectors_gives_expected_max_mean_and_display() {
    let actual = [Pixel([10, 20, 30, 255]), Pixel([100, 100, 100, 200])];
    let expected = [Pixel([10, 24, 25, 255]), Pixel([110, 100, 101, 190])];
    let diff = reference::difference(&actual, &expected);

    assert_eq!(diff.max, [10, 4, 5, 10]);
    assert_eq!(diff.mean, [5.0, 2.0, 3.0, 5.0]);
    assert_eq!(diff.differing, 2);
    assert!(diff.within(10, 5.0));
    assert!(!diff.within(9, 5.0));
    assert!(!diff.within(10, 4.9));
    assert_eq!(
        format!("{diff}"),
        "max=[10, 4, 5, 10], mean=[5.000, 2.000, 3.000, 5.000], differing=2"
    );
}

#[test]
#[should_panic(expected = "pixel lengths differ")]
fn difference_panics_on_mismatched_lengths() {
    let _ = reference::difference(&[Pixel([0; 4])], &[Pixel([0; 4]), Pixel([1; 4])]);
}

#[test]
#[should_panic(expected = "expected 5 fields")]
fn parse_cases_rejects_wrong_field_count() {
    let _ = reference::parse_cases("test,input,effect,parameters,output\n1,a.png,b,c=1\n");
}

#[test]
fn stats_of_constant_image_has_zero_deviation() {
    let constant = [Pixel([42, 128, 200, 255]); 16];
    let s = reference::stats(&constant);
    assert_eq!(s.mean, [42.0, 128.0, 200.0, 255.0]);
    assert_eq!(s.std_dev, [0.0; 4]);

    let pair = [Pixel([0, 10, 20, 255]), Pixel([2, 14, 20, 255])];
    let s2 = reference::stats(&pair);
    assert_eq!(s2.mean, [1.0, 12.0, 20.0, 255.0]);
    assert_eq!(s2.std_dev, [1.0, 2.0, 0.0, 0.0]);
}

#[test]
fn noise_gray_repeat_outputs_differ_with_close_channel_means() {
    let cases = reference::cases();
    let case_a = cases
        .iter()
        .find(|case| case.output.contains("noise-gray-repeat-a"))
        .expect("noise-gray-repeat-a case");
    let case_b = cases
        .iter()
        .find(|case| case.output.contains("noise-gray-repeat-b"))
        .expect("noise-gray-repeat-b case");

    let (size_a, pixels_a) = reference::expected(case_a);
    let (size_b, pixels_b) = reference::expected(case_b);
    assert_eq!(size_a, size_b);

    let diff = reference::difference(&pixels_a, &pixels_b);
    assert!(diff.differing > 0, "repeat noise outputs should differ");

    let stats_a = reference::stats(&pixels_a);
    let stats_b = reference::stats(&pixels_b);
    for c in 0..3 {
        let delta = (stats_a.mean[c] - stats_b.mean[c]).abs();
        assert!(
            delta <= 2.0,
            "channel {c} means differ by {delta}: a={:?}, b={:?}",
            stats_a.mean,
            stats_b.mean
        );
    }
}

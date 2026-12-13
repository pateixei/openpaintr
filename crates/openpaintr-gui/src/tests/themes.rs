//! Tests for curated themes, appearance customizations, live preview with
//! rollback in Preferences, Sun/Moon favorite toggling, and canvas styling.

use super::driver::{TestDriver, text_rects};
use super::*;
use crate::theme::{
    AppearanceSettings, CheckerSize, CheckerStyle, CornerStyle, ResolvedAppearance, SelectionTint,
    SurfaceStyle, Theme, UiDensity, UiScale, WorkspaceBackdrop,
};

fn relative_luminance(color: Color32) -> f64 {
    let channel = |c: u8| {
        let s = f64::from(c) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
}

fn contrast_ratio(a: Color32, b: Color32) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn click_text(driver: &mut TestDriver, text: &str) {
    let output = driver.step();
    let rect = *text_rects(&output, text)
        .first()
        .unwrap_or_else(|| panic!("{text} is not shown"));
    driver.click(rect.center(), PointerButton::Primary, egui::Modifiers::NONE);
    driver.step();
}

#[test]
fn all_curated_themes_render_match_polarity_and_meet_contrast() -> io::Result<()> {
    assert_eq!(
        Theme::LIGHT_THEMES.len() + Theme::DARK_THEMES.len(),
        Theme::ALL.len()
    );
    for theme in Theme::LIGHT_THEMES {
        assert!(!theme.is_dark(), "{theme:?} must be light");
    }
    for theme in Theme::DARK_THEMES {
        assert!(theme.is_dark(), "{theme:?} must be dark");
    }

    let mut driver = TestDriver::new(Document::new(32, 24)?);
    for theme in Theme::ALL {
        let palette = theme.palette();
        let text_contrast = contrast_ratio(palette.text_primary, palette.card_fill);
        assert!(
            text_contrast >= 7.0,
            "{theme:?}: text_primary/card_fill contrast {text_contrast:.2} < 7.0"
        );
        let primary_contrast = contrast_ratio(palette.primary_fg, palette.primary_fill);
        assert!(
            primary_contrast >= 4.5,
            "{theme:?}: primary_fg/primary_fill contrast {primary_contrast:.2} < 4.5"
        );
        let pill_contrast = contrast_ratio(palette.pill_active_fg, palette.pill_active_fill);
        assert!(
            pill_contrast >= 4.5,
            "{theme:?}: pill_active contrast {pill_contrast:.2} < 4.5"
        );
        let error_contrast = contrast_ratio(palette.error, palette.card_fill);
        assert!(
            error_contrast >= 4.5,
            "{theme:?}: error/card_fill contrast {error_contrast:.2} < 4.5"
        );
        if matches!(theme, Theme::HighContrastLight | Theme::HighContrastDark) {
            assert!(
                text_contrast >= 15.0,
                "{theme:?}: high-contrast text ratio {text_contrast:.2} < 15.0"
            );
            assert!(
                primary_contrast >= 7.0,
                "{theme:?}: high-contrast primary ratio {primary_contrast:.2} < 7.0"
            );
            assert!(
                pill_contrast >= 7.0,
                "{theme:?}: high-contrast pill ratio {pill_contrast:.2} < 7.0"
            );
        }
        // Active pill polarity must match its visual darkness (HighContrast themes
        // intentionally invert their active pill polarity relative to `is_dark()`).
        assert_eq!(
            theme.active_pill_is_dark(),
            relative_luminance(palette.pill_active_fill) < 0.25,
            "{theme:?}: active_pill_is_dark disagrees with pill_active_fill luminance"
        );

        driver.app.settings.set_theme(theme);
        driver.app.settings.resolved_appearance().apply(&driver.ctx);
        let visuals = driver.ctx.style().visuals.clone();
        assert_eq!(visuals.dark_mode, theme.is_dark());
        assert_eq!(ResolvedAppearance::active(&driver.ctx).theme, theme);
        assert!(
            !driver.ctx.options(|o| o.zoom_with_keyboard),
            "egui built-in keyboard zoom must stay disabled so canvas zoom shortcuts work"
        );
        let selection_contrast =
            contrast_ratio(visuals.selection.stroke.color, visuals.selection.bg_fill);
        assert!(
            selection_contrast >= 4.5,
            "{theme:?}: egui visuals.selection contrast {selection_contrast:.2} < 4.5"
        );
        if matches!(theme, Theme::HighContrastLight | Theme::HighContrastDark) {
            assert!(
                selection_contrast >= 7.0,
                "{theme:?}: high-contrast egui visuals.selection ratio {selection_contrast:.2} < 7.0"
            );
        }

        driver.app.colors_open = true;
        driver.app.dock.show(DockMode::Layers);
        driver.step();
        driver.app.colors_open = false;
        driver.app.dock.close();
        driver.step();
    }
    Ok(())
}

#[test]
fn surface_styles_corners_backdrop_and_density_apply() -> io::Result<()> {
    let ctx = egui::Context::default();

    // Solid disables glass glow and backdrop blur.
    let solid = ResolvedAppearance::new(
        Theme::VsDark,
        AppearanceSettings {
            surface: SurfaceStyle::Solid,
            glass_glow: true,
            corners: CornerStyle::Sharp,
            workspace_backdrop: WorkspaceBackdrop::Flat,
            density: UiDensity::Compact,
            ui_scale: UiScale::Scale110,
            ..Default::default()
        },
    );
    solid.apply(&ctx);
    let mat = glass::Material::for_appearance(solid);
    assert_eq!(mat.glow.color, Color32::TRANSPARENT);
    assert!(!solid.settings.surface.uses_backdrop());
    assert_eq!(solid.settings.surface.chrome_opacity(), 1.0);
    assert_eq!(
        ctx.style().visuals.window_corner_radius,
        egui::CornerRadius::same(CornerStyle::Sharp.dialog_radius())
    );
    assert_eq!(
        ctx.style().visuals.widgets.inactive.corner_radius,
        egui::CornerRadius::same(CornerStyle::Sharp.widget_radius())
    );
    assert_eq!(
        ctx.style().spacing.item_spacing,
        UiDensity::Compact.item_spacing()
    );
    // `egui::Context::set_zoom_factor` takes effect on the next frame pass.
    let _ = ctx.run(egui::RawInput::default(), |_| {});
    assert!((ctx.zoom_factor() - 1.10).abs() < 1e-4);

    // Glass with glow explicitly off disables glow while keeping backdrop blur.
    let no_glow = ResolvedAppearance::new(
        Theme::Dracula,
        AppearanceSettings {
            surface: SurfaceStyle::Glass,
            glass_glow: false,
            corners: CornerStyle::Subtle,
            density: UiDensity::Spacious,
            ..Default::default()
        },
    );
    no_glow.apply(&ctx);
    assert_eq!(
        glass::Material::for_appearance(no_glow).glow.color,
        Color32::TRANSPARENT
    );
    assert!(no_glow.settings.surface.uses_backdrop());
    assert_eq!(
        ctx.style().spacing.button_padding,
        UiDensity::Spacious.button_padding()
    );

    // Flat workspace backdrop emits uniform vertex colors across the window mesh.
    let mut app = App::with_settings(
        &ctx,
        new_document(32, 24)?,
        GlobalSettings {
            theme: Theme::Nord,
            appearance: AppearanceSettings {
                workspace_backdrop: WorkspaceBackdrop::Flat,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 640.0))),
            ..Default::default()
        },
        |ctx| app.ui_frame(ctx),
    );
    let first_mesh = output
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Mesh(mesh) => Some(mesh),
            _ => None,
        })
        .expect("workspace mesh");
    let expected = Theme::Nord.workspace();
    assert!(
        first_mesh.vertices.iter().all(|v| v.color == expected),
        "flat workspace backdrop must paint uniform workspace color"
    );
    Ok(())
}

#[test]
fn preferences_live_preview_applies_immediately_and_reverts_on_cancel_or_escape() -> io::Result<()>
{
    let mut driver = TestDriver::new(Document::new(16, 16)?);
    driver.step();
    let initial = driver.app.settings;
    assert_eq!(initial.theme, Theme::Light);
    assert!((driver.ctx.zoom_factor() - 1.0).abs() < 1e-4);

    for cancel_with_escape in [true, false] {
        driver
            .app
            .execute_command(&driver.ctx, Command::Preferences);
        driver.step();
        click_text(&mut driver, tr("preferences-appearance"));

        // Click GitHub Dark in the visible first row of dark themes.
        click_text(&mut driver, tr(Theme::GithubDark.label_key()));
        // Live preview updates ctx immediately while committed settings stay untouched.
        assert_eq!(
            ResolvedAppearance::active(&driver.ctx).theme,
            Theme::GithubDark
        );
        assert!(driver.ctx.style().visuals.dark_mode);
        assert_eq!(driver.app.settings, initial);

        // Also mutate scale and checkerboard inside the open Preferences draft.
        {
            let prefs = driver.app.preferences.as_mut().expect("preferences open");
            prefs.settings.appearance.ui_scale = UiScale::Scale125;
            prefs.settings.appearance.checker_style = CheckerStyle::Dark;
        }
        driver.step();
        driver.step();
        assert!((driver.ctx.zoom_factor() - 1.25).abs() < 1e-4);
        assert_eq!(driver.app.checker_style, CheckerStyle::Dark);

        if cancel_with_escape {
            driver.press_key(egui::Key::Escape);
            driver.step();
        } else {
            click_text(&mut driver, tr("cancel"));
        }
        driver.step();

        assert!(driver.app.preferences.is_none());
        assert_eq!(driver.app.settings, initial);
        assert_eq!(ResolvedAppearance::active(&driver.ctx).theme, Theme::Light);
        assert!(!driver.ctx.style().visuals.dark_mode);
        assert!((driver.ctx.zoom_factor() - 1.0).abs() < 1e-4);
        assert_eq!(driver.app.checker_style, CheckerStyle::Light);
    }

    // Confirming with OK commits and keeps the customized appearance.
    driver
        .app
        .execute_command(&driver.ctx, Command::Preferences);
    driver.step();
    {
        let prefs = driver.app.preferences.as_mut().expect("preferences open");
        prefs.settings.set_theme(Theme::Dracula);
        prefs.settings.appearance.surface = SurfaceStyle::Solid;
        prefs.settings.appearance.corners = CornerStyle::Sharp;
        prefs.settings.appearance.ui_scale = UiScale::Scale110;
        prefs.settings.appearance.checker_style = CheckerStyle::Dark;
        prefs.settings.appearance.checker_size = CheckerSize::Large;
        prefs.settings.appearance.selection_tint = SelectionTint::Amber;
    }
    driver.step();
    click_text(&mut driver, tr("ok"));
    driver.step();
    assert!(driver.app.preferences.is_none());
    assert_eq!(driver.app.settings.theme, Theme::Dracula);
    assert_eq!(driver.app.settings.last_dark_theme, Theme::Dracula);
    assert_eq!(driver.app.settings.appearance.surface, SurfaceStyle::Solid);
    assert_eq!(driver.app.settings.appearance.corners, CornerStyle::Sharp);
    assert_eq!(driver.app.settings.appearance.ui_scale, UiScale::Scale110);
    assert_eq!(
        driver.app.settings.appearance.checker_style,
        CheckerStyle::Dark
    );
    assert_eq!(
        driver.app.settings.appearance.checker_size,
        CheckerSize::Large
    );
    assert_eq!(
        driver.app.settings.appearance.selection_tint,
        SelectionTint::Amber
    );
    assert_eq!(
        ResolvedAppearance::active(&driver.ctx).theme,
        Theme::Dracula
    );
    assert!((driver.ctx.zoom_factor() - 1.10).abs() < 1e-4);
    assert_eq!(driver.app.checker_style, CheckerStyle::Dark);
    Ok(())
}

#[test]
fn sun_moon_toggle_switches_between_favorite_light_and_dark_themes() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(16, 16)?);
    driver.app.settings.set_theme(Theme::WarmPaper);
    driver.app.settings.set_theme(Theme::Nord);
    driver.app.settings.resolved_appearance().apply(&driver.ctx);
    assert_eq!(driver.app.settings.theme, Theme::Nord);
    assert_eq!(driver.app.settings.last_light_theme, Theme::WarmPaper);
    assert_eq!(driver.app.settings.last_dark_theme, Theme::Nord);

    let find_theme_pill = |output: &egui::FullOutput| -> Rect {
        fn search(shape: &egui::Shape) -> Option<Rect> {
            match shape {
                egui::Shape::Rect(rect)
                    if rect.corner_radius == egui::CornerRadius::same(14)
                        && rect.rect.top() < crate::TITLE_BAR_HEIGHT =>
                {
                    Some(rect.rect)
                }
                egui::Shape::Vec(list) => list.iter().find_map(search),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|clipped| search(&clipped.shape))
            .expect("title bar sun/moon theme pill")
    };

    let output = driver.step();
    let pill = find_theme_pill(&output);
    let sun_pos = pos2(pill.left() + pill.width() * 0.25, pill.center().y);
    let moon_pos = pos2(pill.left() + pill.width() * 0.75, pill.center().y);
    driver.click(sun_pos, PointerButton::Primary, egui::Modifiers::NONE);
    driver.step();
    assert_eq!(driver.app.settings.theme, Theme::WarmPaper);
    assert!(!driver.ctx.style().visuals.dark_mode);

    driver.click(moon_pos, PointerButton::Primary, egui::Modifiers::NONE);
    driver.step();
    assert_eq!(driver.app.settings.theme, Theme::Nord);
    assert!(driver.ctx.style().visuals.dark_mode);
    Ok(())
}

#[test]
fn selection_tint_updates_mask_overlay_and_invalidates_cache() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(32, 32)?);
    let selection = Selection::from_coverage((32, 32), |(x, y)| {
        if (4..20).contains(&x) && (4..20).contains(&y) {
            255
        } else {
            0
        }
    })?;
    driver.app.tab_mut().editor.selection = Some(selection);

    let has_tint = |output: &egui::FullOutput, rgb: [u8; 3]| -> bool {
        let expected = Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 85);
        fn check_shape(shape: &egui::Shape, expected: Color32) -> bool {
            match shape {
                egui::Shape::Mesh(mesh) => mesh.vertices.iter().any(|v| v.color == expected),
                egui::Shape::Vec(list) => list.iter().any(|s| check_shape(s, expected)),
                _ => false,
            }
        }
        output
            .shapes
            .iter()
            .any(|clipped| check_shape(&clipped.shape, expected))
    };

    driver.app.settings.appearance.selection_tint = SelectionTint::Violet;
    driver.app.settings.resolved_appearance().apply(&driver.ctx);
    let violet_out = driver.step();
    assert!(has_tint(
        &violet_out,
        SelectionTint::Violet.rgb(Theme::Light)
    ));

    driver.app.settings.appearance.selection_tint = SelectionTint::Amber;
    driver.app.settings.resolved_appearance().apply(&driver.ctx);
    let amber_out = driver.step();
    assert!(has_tint(&amber_out, SelectionTint::Amber.rgb(Theme::Light)));
    assert!(!has_tint(
        &amber_out,
        SelectionTint::Violet.rgb(Theme::Light)
    ));

    // SelectionTint::ThemeAccent must also invalidate the mask overlay cache when
    // the active theme changes without changing `selection_tint`.
    driver.app.settings.appearance.selection_tint = SelectionTint::ThemeAccent;
    driver.app.settings.set_theme(Theme::GithubLight);
    driver.app.settings.resolved_appearance().apply(&driver.ctx);
    let gh_light = driver.step();
    assert!(has_tint(
        &gh_light,
        SelectionTint::ThemeAccent.rgb(Theme::GithubLight)
    ));

    driver.app.settings.set_theme(Theme::Monokai);
    driver.app.settings.resolved_appearance().apply(&driver.ctx);
    let monokai = driver.step();
    assert!(has_tint(
        &monokai,
        SelectionTint::ThemeAccent.rgb(Theme::Monokai)
    ));
    assert!(!has_tint(
        &monokai,
        SelectionTint::ThemeAccent.rgb(Theme::GithubLight)
    ));
    Ok(())
}

#[test]
fn checker_size_scales_canvas_uvs_and_checker_style_refreshes_glass_backdrop() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(64, 64)?);

    let checker_uv_max = |driver: &mut TestDriver| -> Vec2 {
        let checker_id = driver.app.checker.id();
        let output = driver.step();
        let canvas_rect = driver.app.dock.image;
        fn find(shape: &egui::Shape, id: egui::TextureId, canvas: Rect) -> Option<Vec2> {
            match shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id == id && mesh.vertices.len() >= 4 => {
                    let bounds = mesh.calc_bounds();
                    if (bounds.min - canvas.min).length() < 1.0
                        && (bounds.max - canvas.max).length() < 1.0
                    {
                        let max_u = mesh.vertices.iter().map(|v| v.uv.x).fold(0.0_f32, f32::max);
                        let max_v = mesh.vertices.iter().map(|v| v.uv.y).fold(0.0_f32, f32::max);
                        Some(vec2(max_u, max_v))
                    } else {
                        None
                    }
                }
                egui::Shape::Vec(list) => list.iter().find_map(|s| find(s, id, canvas)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|clipped| find(&clipped.shape, checker_id, canvas_rect))
            .expect("canvas checkerboard mesh")
    };

    driver.app.settings.appearance.checker_size = CheckerSize::Small;
    driver.app.settings.resolved_appearance().apply(&driver.ctx);
    let uv_small = checker_uv_max(&mut driver);

    driver.app.settings.appearance.checker_size = CheckerSize::Large;
    driver.app.settings.resolved_appearance().apply(&driver.ctx);
    let uv_large = checker_uv_max(&mut driver);

    assert!(
        (uv_small.x - 8.0).abs() < 0.01 && (uv_large.x - 2.0).abs() < 0.01,
        "expected 64/8=8 and 64/32=2 tiles, got {uv_small:?} vs {uv_large:?}"
    );

    // Changing CheckerStyle updates the glass backdrop matte for transparent canvases.
    let mut thumbs = crate::thumbnails::Thumbnails::default();
    let mut display = crate::color_view::DisplayTransform::default();
    let doc = Document::new(16, 16)?;
    let transparent = vec![openpaintr_core::Pixel([0, 0, 0, 0]); 16 * 16];
    thumbs.composited((16, 16), (0, 0), (15, 15), &transparent);
    thumbs.refresh(
        &driver.ctx,
        &doc,
        &mut display,
        false,
        CheckerStyle::Light.average_luma(),
    );
    assert!(
        (thumbs.backdrop_matte() - CheckerStyle::Light.average_luma()).abs() < 1e-6,
        "initial backdrop matte should match Light checkerboard"
    );
    let before = thumbs
        .backdrop
        .as_ref()
        .expect("light backdrop texture")
        .id();
    // Refresh again with Dark matte and verify backdrop regenerates for the new matte.
    thumbs.refresh(
        &driver.ctx,
        &doc,
        &mut display,
        false,
        CheckerStyle::Dark.average_luma(),
    );
    assert_eq!(thumbs.backdrop.as_ref().unwrap().id(), before);
    assert!(
        (thumbs.backdrop_matte() - CheckerStyle::Dark.average_luma()).abs() < 1e-6,
        "backdrop matte should update when CheckerStyle changes"
    );
    Ok(())
}

#[test]
fn appearance_reset_restores_defaults_and_respects_cancel_and_ok() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(16, 16)?);
    driver.app.settings.set_theme(Theme::TokyoNight);
    driver.app.settings.appearance = AppearanceSettings {
        surface: SurfaceStyle::Solid,
        glass_glow: false,
        corners: CornerStyle::Sharp,
        workspace_backdrop: WorkspaceBackdrop::Flat,
        density: UiDensity::Compact,
        ui_scale: UiScale::Scale125,
        checker_style: CheckerStyle::Dark,
        checker_size: CheckerSize::Large,
        selection_tint: SelectionTint::Magenta,
    };
    driver.app.settings.resolved_appearance().apply(&driver.ctx);
    driver.app.sync_checker(CheckerStyle::Dark);
    driver.step();
    driver.step();
    let customized = driver.app.settings;

    // Reset in Preferences draft previews defaults immediately, but Cancel reverts.
    driver
        .app
        .execute_command(&driver.ctx, Command::Preferences);
    driver.step();
    driver
        .app
        .preferences
        .as_mut()
        .unwrap()
        .settings
        .reset_appearance();
    driver.step();
    driver.step();
    assert_eq!(ResolvedAppearance::active(&driver.ctx).theme, Theme::Light);
    assert!((driver.ctx.zoom_factor() - 1.0).abs() < 1e-4);
    assert_eq!(driver.app.checker_style, CheckerStyle::Light);

    driver.press_key(egui::Key::Escape);
    driver.step();
    driver.step();
    assert_eq!(driver.app.settings, customized);
    assert_eq!(
        ResolvedAppearance::active(&driver.ctx).theme,
        Theme::TokyoNight
    );
    assert!((driver.ctx.zoom_factor() - 1.25).abs() < 1e-4);
    assert_eq!(driver.app.checker_style, CheckerStyle::Dark);

    // Confirming with OK commits the reset.
    driver
        .app
        .execute_command(&driver.ctx, Command::Preferences);
    driver.step();
    driver
        .app
        .preferences
        .as_mut()
        .unwrap()
        .settings
        .reset_appearance();
    driver.step();
    click_text(&mut driver, tr("ok"));
    driver.step();
    assert_eq!(driver.app.settings.theme, Theme::Light);
    assert_eq!(driver.app.settings.last_light_theme, Theme::Light);
    assert_eq!(driver.app.settings.last_dark_theme, Theme::Dark);
    assert_eq!(
        driver.app.settings.appearance,
        AppearanceSettings::default()
    );
    assert!((driver.ctx.zoom_factor() - 1.0).abs() < 1e-4);
    assert_eq!(driver.app.checker_style, CheckerStyle::Light);
    Ok(())
}

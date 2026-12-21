use super::scripts;
use std::sync::Arc;

use emath::{Align, Vec2, vec2};
use epaint::{
    Color32, FontFamily, FontId, Stroke,
    text::{FontData, FontDefinitions, Fonts, Galley, Glyph, LayoutJob, LayoutSection, TextFormat},
};
use gfx::{RULE_NONZERO, path::Path as GfxPath};
use openpaintr_core::Pixel;

use super::{
    drag::HandleDrag,
    glyph_outlines::OutlineFonts,
    installed_fonts::{FaceSource, InstalledFamily, MAX_FONT_FILE},
    paint::{self, Paint},
    render_settings::{AaMode, TextStyle},
    selection::{Point, Selection},
    tolerance::StrokeBlend,
    vector_tools::{CoverageMask, rasterize_path_analytical, rasterize_path_ssaa, trace_path},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlign {
    pub const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Left => "left-align",
            Self::Center => "center-align",
            Self::Right => "right-align",
        }
    }

    fn egui(self) -> Align {
        match self {
            Self::Left => Align::LEFT,
            Self::Center => Align::Center,
            Self::Right => Align::RIGHT,
        }
    }
}

pub struct FontCatalog {
    /// The built-in families first, then the installed ones by name.
    pub families: Vec<String>,
    /// Families whose bold file was found.
    bold_families: Vec<String>,
    simplified_chinese: bool,
    /// The families found installed, whether or not their fonts are loaded.
    installed: Vec<InstalledFamily>,
    /// The definitions of the built-in fonts and the installed families that
    /// were used.
    definitions: FontDefinitions,
    loaded: Vec<String>,
    /// Families whose files could not be read, with the reason.
    failed: Vec<String>,
    fonts: Fonts,
    outlines: OutlineFonts,
}

/// Built-in family IDs; [`family_label_key`] gives their translations.
pub const DEFAULT_FAMILY: &str = "Default (Sans)";
pub const MONOSPACE_FAMILY: &str = "Monospace";

/// The translation key of a built-in family's name; other families are shown
/// by their own names.
pub fn family_label_key(family: &str) -> Option<&'static str> {
    match family {
        DEFAULT_FAMILY => Some("default-sans"),
        MONOSPACE_FAMILY => Some("monospace"),
        _ => None,
    }
}

impl Default for FontCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl FontCatalog {
    pub fn new() -> Self {
        Self::preferring(false)
    }

    /// The bundled fonts, with Chinese forms of shared characters first if
    /// `simplified_chinese`. The installed families come with
    /// [`Self::set_installed`].
    pub fn preferring(simplified_chinese: bool) -> Self {
        let definitions = scripts::fonts(simplified_chinese);
        let outlines = OutlineFonts::new(definitions.clone());
        let fonts = Fonts::new(4096, Default::default(), definitions.clone());
        Self {
            families: vec![DEFAULT_FAMILY.to_owned(), MONOSPACE_FAMILY.to_owned()],
            bold_families: Vec::new(),
            simplified_chinese,
            installed: Vec::new(),
            definitions,
            loaded: Vec::new(),
            failed: Vec::new(),
            fonts,
            outlines,
        }
    }

    /// The installed families found by [`crate::installed_fonts::discover`].
    /// Families already loaded stay loaded if they are still installed.
    pub fn set_installed(&mut self, installed: &[InstalledFamily]) {
        let before = std::mem::take(&mut self.installed);
        self.installed = installed
            .iter()
            .filter(|family| !is_built_in(&family.name))
            .cloned()
            .collect();
        self.failed.clear();
        self.families.truncate(2);
        self.families
            .extend(self.installed.iter().map(|family| family.name.clone()));
        // What stays loaded is what is still installed in the same files.
        let kept: Vec<String> = self
            .loaded
            .iter()
            .filter(|name| {
                let find =
                    |list: &[InstalledFamily]| list.iter().find(|f| &f.name == *name).cloned();
                find(&before).is_some() && find(&before) == find(&self.installed)
            })
            .cloned()
            .collect();
        if kept.len() != self.loaded.len() {
            self.reload(kept);
        }
    }

    /// An empty catalog that lists the same installed families, for previews
    /// that must not keep every font they show loaded in this one.
    pub fn scratch(&self) -> Self {
        let mut scratch = Self::preferring(self.simplified_chinese);
        scratch.set_installed(&self.installed);
        scratch
    }

    /// How many installed families are loaded.
    pub fn loaded_count(&self) -> usize {
        self.loaded.len()
    }

    /// `text` drawn in `family` as white pixels whose alpha is the coverage, on a
    /// transparent area of `size`, for a preview of the family.
    pub fn sample(&mut self, family: &str, text: &str, size_px: f32, size: Point) -> Vec<Pixel> {
        let mut session = TextSession::new(
            vec2(2.0, 2.0),
            Pixel([255, 255, 255, 255]),
            TextParams {
                family: family.to_owned(),
                size_px,
                ..TextParams::default()
            },
        );
        session.text = text.to_owned();
        let base = vec![Pixel::default(); size.0 as usize * size.1 as usize];
        session.render_preview(
            self,
            &base,
            size,
            None,
            AaMode::Analytical,
            TextStyle::Smooth,
        )
    }

    /// The installed families, whether loaded or not.
    pub fn installed(&self) -> &[InstalledFamily] {
        &self.installed
    }

    /// Whether `name` is a family that can be drawn with: a built-in one, or
    /// an installed one whose files could be read so far.
    pub fn offers(&self, name: &str) -> bool {
        name.is_empty() || self.families.iter().any(|family| family == name)
    }

    /// Whether the files of `name` were found unreadable when it was first used.
    pub fn failed(&self, name: &str) -> bool {
        self.failed.iter().any(|family| family == name)
    }

    /// Loads the fonts of an installed family if it was not yet; built-in and
    /// unknown names need nothing. A family whose file cannot be read is
    /// removed from the list, so that it falls back to the default.
    pub fn ensure_loaded(&mut self, name: &str) {
        if self.load_family_without_rebuild(name) {
            self.rebuild();
        }
    }

    fn load_family_without_rebuild(&mut self, name: &str) -> bool {
        if is_built_in(name) || self.loaded.iter().any(|loaded| loaded == name) || self.failed(name)
        {
            return false;
        }
        let Some(family) = self
            .installed
            .iter()
            .find(|family| family.name == name)
            .cloned()
        else {
            return false;
        };
        let Some(regular) = read_face(&family.regular) else {
            self.families.retain(|existing| existing != name);
            self.failed.push(name.to_owned());
            return false;
        };
        self.insert(&face_key(name, false), regular);
        if let Some(bold) = family.bold.as_ref().and_then(read_face) {
            self.insert(&face_key(name, true), bold);
            self.bold_families.push(name.to_owned());
        }
        self.loaded.push(name.to_owned());
        true
    }

    /// Loads exactly the families in `names` again, from the files found.
    fn reload(&mut self, names: Vec<String>) {
        self.definitions = scripts::fonts(self.simplified_chinese);
        self.loaded.clear();
        self.bold_families.clear();
        for name in names {
            self.load_family_without_rebuild(&name);
        }
        self.rebuild();
    }

    fn insert(&mut self, key: &str, data: FontData) {
        self.definitions
            .font_data
            .insert(key.to_owned(), Arc::new(data));
        let mut family = vec![key.to_owned()];
        family.extend(
            self.definitions.families[&FontFamily::Proportional]
                .iter()
                .cloned(),
        );
        // The built-in fonts are fallbacks for characters a face lacks.
        family.dedup();
        self.definitions
            .families
            .insert(FontFamily::Name(Arc::from(key)), family);
    }

    fn rebuild(&mut self) {
        self.outlines = OutlineFonts::new(self.definitions.clone());
        self.fonts = Fonts::new(4096, Default::default(), self.definitions.clone());
    }

    fn font_family(&self, name: &str) -> FontFamily {
        match name {
            "" | DEFAULT_FAMILY => FontFamily::Proportional,
            MONOSPACE_FAMILY => FontFamily::Monospace,
            other if self.families.iter().any(|f| f == other) => {
                FontFamily::Name(Arc::from(face_key(other, false)))
            }
            _ => FontFamily::Proportional,
        }
    }

    /// The family of a font's bold file, if it has one.
    fn bold_family(&self, name: &str) -> Option<FontFamily> {
        self.bold_families
            .iter()
            .any(|family| family == name)
            .then(|| FontFamily::Name(Arc::from(face_key(name, true))))
    }

    /// The family to draw `params` with, and whether bold must be simulated.
    fn face(&self, params: &TextParams, style: TextStyle) -> (FontFamily, bool) {
        let real_bold = (params.bold && style == TextStyle::Sharp)
            .then(|| self.bold_family(&params.family))
            .flatten();
        match real_bold {
            Some(family) => (family, false),
            None => (self.font_family(&params.family), params.bold),
        }
    }

    /// Positions the glyphs, with one point per canvas pixel.
    fn layout(&mut self, session: &TextSession, family: FontFamily) -> Arc<Galley> {
        self.fonts.begin_pass(4096, Default::default());
        let text = if session.text.is_empty() {
            " ".to_owned()
        } else {
            scripts::display(&session.text).into_owned()
        };
        let color = Color32::WHITE;
        let line_w = (session.params.size_px * 0.075).max(1.0);
        let format = TextFormat {
            font_id: FontId::new(session.params.size_px, family),
            color,
            italics: session.params.italic,
            underline: if session.params.underline {
                Stroke::new(line_w, color)
            } else {
                Stroke::NONE
            },
            strikethrough: if session.params.strikethrough {
                Stroke::new(line_w, color)
            } else {
                Stroke::NONE
            },
            ..Default::default()
        };
        let job = LayoutJob {
            text: text.clone(),
            sections: vec![LayoutSection {
                leading_space: 0.0,
                byte_range: 0..text.len(),
                format,
            }],
            halign: session.params.align.egui(),
            break_on_newline: true,
            ..Default::default()
        };
        let resolution = layout_resolution(session.params.size_px);
        self.fonts.with_pixels_per_point(resolution).layout_job(job)
    }
}

/// Whether `name` is one of the built-in families.
fn is_built_in(name: &str) -> bool {
    matches!(name, DEFAULT_FAMILY | MONOSPACE_FAMILY)
}

/// The data of one face of an installed font file, if it can be read.
fn read_face(source: &FaceSource) -> Option<FontData> {
    let bytes = crate::files::read_capped(&source.path, MAX_FONT_FILE).ok()?;
    let mut data = FontData::from_owned(bytes);
    data.index = source.index;
    Some(data)
}

/// The font definition name of an installed family's regular or bold face. It
/// is kept apart from the shown name, so that the bold face of `Example` and a
/// family named `Example Bold` never share one, and from the names of the
/// built-in fonts.
fn face_key(family: &str, bold: bool) -> String {
    let style = if bold { "bold" } else { "regular" };
    format!("installed/{style}/{family}")
}

/// Smooth text applies its edge curve to coverage this much finer than a pixel.
const SMOOTH_ANALYTICAL_SCALE: u32 = 4;
/// Each cell then holds a full 4 x 4 supersample.
const SMOOTH_SSAA_SCALE: u32 = 2;

/// egui's curve for text, `2c - c^2`, which thickens partially covered edges.
fn emphasize(coverage: u8) -> u8 {
    let c = u32::from(coverage);
    ((2 * 255 * c - c * c + 127) / 255) as u8
}

/// Coverage of the combined shapes in the given style.
fn text_coverage(
    paths: &mut [GfxPath],
    size: Point,
    aa_mode: AaMode,
    style: TextStyle,
) -> CoverageMask<u8> {
    // Paths are in canvas pixels times the antialiasing mode's path scale
    // times this resolution.
    let resolution = match (style, aa_mode) {
        (TextStyle::Sharp, _) => 1,
        (TextStyle::Smooth, AaMode::Analytical) => SMOOTH_ANALYTICAL_SCALE,
        (TextStyle::Smooth, AaMode::Ssaa4x4) => SMOOTH_SSAA_SCALE,
    };
    let fine = (
        size.0.saturating_mul(resolution),
        size.1.saturating_mul(resolution),
    );
    let shape = |path: &mut GfxPath| {
        let coverage = match aa_mode {
            AaMode::Analytical => rasterize_path_analytical(path, RULE_NONZERO, fine),
            AaMode::Ssaa4x4 => rasterize_path_ssaa(path, RULE_NONZERO, fine)
                .map(super::stroke_raster::mask16_to_u8),
        };
        match style {
            TextStyle::Sharp => coverage,
            // The curve applies to fine cells, so it barely thickens edges.
            TextStyle::Smooth => coverage.downsample(resolution, emphasize),
        }
    };
    // Each shape is rasterized on its own and then combined: fonts disagree on
    // the winding of their contours, so overlaps could cancel out.
    let combined = CoverageMask::combined(paths.iter_mut().map(shape).collect(), u8::max);
    match style {
        TextStyle::Sharp => combined.map(emphasize),
        TextStyle::Smooth => combined,
    }
}

/// Largest font size whose Sharp baselines are rounded to pixel rows.
const SNAPPED_BASELINE_SIZE: f32 = 48.0;

/// Glyph pixels up to which egui lays text out at a finer resolution.
const LAYOUT_GLYPH_PIXELS: f32 = 240.0;

/// Pixels per point for the layout. egui rounds positions to this grid and also
/// draws every glyph at this resolution into its font atlas: finer for small
/// text, where rounding shows, and coarser for large text, whose glyphs would
/// overflow the atlas and be redrawn on every keystroke.
fn layout_resolution(size_px: f32) -> f32 {
    (LAYOUT_GLYPH_PIXELS / size_px).floor().clamp(1.0, 4.0)
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextParams {
    pub family: String,
    pub size_px: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub align: TextAlign,
    pub blend: StrokeBlend,
}

impl Default for TextParams {
    fn default() -> Self {
        Self {
            family: DEFAULT_FAMILY.to_owned(),
            size_px: 28.0,
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            align: TextAlign::Left,
            blend: StrokeBlend::Normal,
        }
    }
}

#[derive(Clone)]
pub struct TextSession {
    pub anchor: Vec2,
    pub text: String,
    pub color: Pixel,
    pub params: TextParams,
    pub last_bounds: Vec2,
    pub dragging_anchor: Option<HandleDrag<(), Vec2>>,
}

impl TextSession {
    pub fn new(anchor: Vec2, color: Pixel, mut params: TextParams) -> Self {
        params.size_px = params.size_px.clamp(6.0, 240.0);
        let min_h = params.size_px.max(12.0);
        Self {
            anchor,
            text: String::new(),
            color,
            params,
            last_bounds: vec2(24.0, min_h),
            dragging_anchor: None,
        }
    }

    pub fn nudge(&mut self, dx: f32, dy: f32) {
        self.anchor += vec2(dx, dy);
    }

    pub fn render_preview(
        &mut self,
        catalog: &mut FontCatalog,
        base_layer: &[Pixel],
        size: Point,
        selection: Option<&Selection>,
        aa_mode: AaMode,
        style: TextStyle,
    ) -> Vec<Pixel> {
        let mut out = base_layer.to_vec();
        if size.0 == 0 || size.1 == 0 {
            return out;
        }
        let paints = self.paints(catalog, size, aa_mode, style);
        paint::apply(&mut out, paint::whole(size), selection, &paints);
        out
    }

    /// What the text paints on the canvas. Also measures it.
    pub fn paints(
        &mut self,
        catalog: &mut FontCatalog,
        size: Point,
        aa_mode: AaMode,
        style: TextStyle,
    ) -> Vec<Paint<'static>> {
        if self.text.trim().is_empty() || size.0 == 0 || size.1 == 0 {
            self.last_bounds = vec2(12.0, self.params.size_px.max(12.0));
            return Vec::new();
        }
        catalog.ensure_loaded(&self.params.family);
        let (family, simulate_bold) = catalog.face(&self.params, style);
        let galley = catalog.layout(self, family.clone());
        self.last_bounds = galley.size().max(vec2(12.0, self.params.size_px.max(12.0)));

        let resolution = match (style, aa_mode) {
            (TextStyle::Sharp, _) => 1,
            (TextStyle::Smooth, AaMode::Analytical) => SMOOTH_ANALYTICAL_SCALE,
            (TextStyle::Smooth, AaMode::Ssaa4x4) => SMOOTH_SSAA_SCALE,
        };
        let scale = aa_mode.path_scale() * resolution as f32;
        let mut paths = self.paths(catalog, &galley, &family, simulate_bold, style, scale);
        let color = self.color;
        vec![Paint {
            coverage: text_coverage(&mut paths, size, aa_mode, style),
            color: Box::new(move |_| color),
            blend: self.params.blend,
        }]
    }

    /// The outlines of the glyphs and decoration lines of a layout, in canvas
    /// coordinates multiplied by `scale`.
    fn paths(
        &self,
        catalog: &mut FontCatalog,
        galley: &Galley,
        family: &FontFamily,
        simulate_bold: bool,
        style: TextStyle,
        scale: f32,
    ) -> Vec<GfxPath> {
        let size = self.params.size_px;
        // Bold is simulated by drawing each glyph again, slightly to the right.
        let bold_dx = simulate_bold.then(|| (size * 0.045).clamp(0.45, 2.2));
        let line_width = (size * 0.075).max(1.0);
        let mut paths = Vec::new();
        for row in &galley.rows {
            let origin = self.anchor + row.pos.to_vec2();
            for glyph in &row.glyphs {
                let Some(outline) = catalog.outlines.glyph(family, glyph.chr, size) else {
                    continue;
                };
                let mut pen = origin + glyph.pos.to_vec2() + vec2(0.0, outline.y_offset);
                // Rounding sharpens small text; on large text it only moves it.
                if style == TextStyle::Sharp && size <= SNAPPED_BASELINE_SIZE {
                    pen.y = pen.y.round();
                }
                // Italic slants the glyph from its lowest point.
                let bottom = pen.y + outline.bottom();
                let slant = if self.params.italic { 0.25 } else { 0.0 };
                let mut path = GfxPath::default();
                for offset in std::iter::once(0.0).chain(bold_dx) {
                    outline.trace(&mut path, pen.to_pos2(), |x, y| {
                        ((x + offset + slant * (bottom - y)) * scale, y * scale)
                    });
                }
                paths.push(path);
            }
            let underline = |glyph: &Glyph| glyph.logical_rect().bottom();
            let strikethrough = |glyph: &Glyph| glyph.logical_rect().center().y;
            let decorations = [
                (self.params.underline, underline as fn(&Glyph) -> f32),
                (self.params.strikethrough, strikethrough),
            ];
            for (_, y_of) in decorations.into_iter().filter(|(enabled, _)| *enabled) {
                // One line per run of glyphs at the same height.
                for run in row.glyphs.chunk_by(|a, b| y_of(a) == y_of(b)) {
                    let (Some(first), Some(last)) = (run.first(), run.last()) else {
                        continue;
                    };
                    let mut y = y_of(first);
                    // As egui places lines, to a quarter of a pixel.
                    Stroke::new(line_width, Color32::WHITE).round_center_to_pixel(4.0, &mut y);
                    let top = origin.y + y - line_width * 0.5;
                    let corners = [
                        (origin.x + first.pos.x, top),
                        (origin.x + last.max_x(), top),
                        (origin.x + last.max_x(), top + line_width),
                        (origin.x + first.pos.x, top + line_width),
                    ];
                    let mut path = GfxPath::default();
                    trace_path(
                        &mut path,
                        corners.map(|(x, y)| (x * scale, y * scale)),
                        true,
                    );
                    paths.push(path);
                }
            }
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_family_named_like_another_ones_bold_face_keeps_its_own_face() {
        use crate::installed_fonts::{FaceSource, InstalledFamily};
        let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/");
        let face = |file: &str| FaceSource {
            path: format!("{fonts}{file}").into(),
            index: 0,
        };
        let (jp, sc) = ("NotoSansJP-Regular.ttf", "NotoSansSC-Regular.ttf");
        let installed = [
            InstalledFamily {
                name: "Example".to_owned(),
                regular: face(sc),
                bold: Some(face(jp)),
            },
            InstalledFamily {
                name: "Example Bold".to_owned(),
                regular: face(sc),
                bold: None,
            },
        ];
        let size = |file: &str| std::fs::metadata(format!("{fonts}{file}")).unwrap().len() as usize;
        for order in [["Example", "Example Bold"], ["Example Bold", "Example"]] {
            let mut catalog = FontCatalog::new();
            catalog.set_installed(&installed);
            for name in order {
                catalog.ensure_loaded(name);
            }
            let data = |family: FontFamily| {
                let names = &catalog.definitions.families[&family];
                catalog.definitions.font_data[&names[0]].font.len()
            };
            let bold = TextParams {
                family: "Example".to_owned(),
                bold: true,
                ..TextParams::default()
            };
            let (example_bold, simulated) = catalog.face(&bold, TextStyle::Sharp);
            assert!(!simulated);
            assert_eq!(data(example_bold), size(jp), "{order:?}");
            let other = catalog.font_family("Example Bold");
            assert_eq!(data(other), size(sc), "{order:?}");
        }
    }

    #[test]
    fn text_renders_with_ssaa_partial_alpha() {
        let mut catalog = FontCatalog::new();
        let size = (48, 32);
        let base = vec![Pixel::default(); (size.0 * size.1) as usize];
        let mut session = TextSession::new(
            vec2(4.0, 4.0),
            Pixel([25, 45, 210, 255]),
            TextParams {
                size_px: 20.0,
                bold: true,
                italic: true,
                underline: true,
                ..TextParams::default()
            },
        );
        session.text = "Aa".to_owned();
        let pixels = session.render_preview(
            &mut catalog,
            &base,
            size,
            None,
            AaMode::Analytical,
            TextStyle::Sharp,
        );
        assert!(pixels.iter().any(|p| p.0[3] > 200));
        assert!(pixels.iter().any(|p| (1..255).contains(&p.0[3])));
    }

    /// Text over a transparent layer, in an opaque color.
    fn coverage(
        text: &str,
        size_px: f32,
        size: Point,
        aa_mode: AaMode,
        style: TextStyle,
    ) -> Vec<u8> {
        let params = TextParams {
            size_px,
            ..TextParams::default()
        };
        let mut session = TextSession::new(vec2(5.3, 4.6), Pixel([0, 0, 0, 255]), params);
        session.text = text.to_owned();
        let base = vec![Pixel::default(); (size.0 * size.1) as usize];
        session
            .render_preview(&mut FontCatalog::new(), &base, size, None, aa_mode, style)
            .iter()
            .map(|pixel| pixel.0[3])
            .collect()
    }

    #[test]
    fn text_edges_follow_the_antialiasing_mode() {
        let size = (200, 70);
        for style in TextStyle::ALL {
            let analytical = coverage("Ag 45", 48.0, size, AaMode::Analytical, style);
            let supersampled = coverage("Ag 45", 48.0, size, AaMode::Ssaa4x4, style);
            assert_ne!(analytical, supersampled, "{style:?}");
        }
        // 4 x 4 supersampling has 17 levels of coverage, which Sharp thickens.
        let levels: Vec<u8> = (0..=16_u32)
            .map(|count| super::super::stroke_raster::mask16_to_u8(((1_u32 << count) - 1) as u16))
            .map(emphasize)
            .collect();
        let sharp = coverage("Ag 45", 48.0, size, AaMode::Ssaa4x4, TextStyle::Sharp);
        assert!(sharp.iter().all(|alpha| levels.contains(alpha)));
    }

    #[test]
    fn sharp_text_is_heavier_than_smooth_text() {
        let size = (300, 40);
        for aa_mode in AaMode::ALL {
            let ink = |style| -> u64 {
                coverage("Hamburgefonts", 13.0, size, aa_mode, style)
                    .into_iter()
                    .map(u64::from)
                    .sum()
            };
            assert!(
                ink(TextStyle::Sharp) > ink(TextStyle::Smooth),
                "{aa_mode:?}"
            );
        }
    }

    #[test]
    fn only_sharp_bold_uses_a_bold_file() {
        let mut catalog = FontCatalog::new();
        for family in catalog.families.clone() {
            let params = TextParams {
                family: family.clone(),
                bold: true,
                ..TextParams::default()
            };
            let (smooth, simulated) = catalog.face(&params, TextStyle::Smooth);
            assert_eq!(smooth, catalog.font_family(&family));
            assert!(simulated);
            let (sharp, simulated) = catalog.face(&params, TextStyle::Sharp);
            assert_eq!(simulated, catalog.bold_family(&family).is_none());
            assert_eq!(sharp != smooth, !simulated, "{family}");
            // A real bold face is wider, and egui lays it out.
            if !simulated {
                let mut session = TextSession::new(Vec2::ZERO, Pixel::default(), params);
                session.text = "Hamburgefonts".into();
                let bold = catalog.layout(&session, sharp).size().x;
                assert!(bold > catalog.layout(&session, smooth).size().x, "{family}");
            }
        }
        // The built-in fonts have none.
        assert!(catalog.bold_family(DEFAULT_FAMILY).is_none());
    }

    #[test]
    fn long_large_text_renders_to_the_end() {
        // Far more distinct glyphs than a font atlas holds at this size.
        let text: String = ('a'..='z')
            .chain('A'..='Z')
            .chain("こんにちは日本語汉字测试样例水火木金土山川田人口目耳手足力".chars())
            .chain(['W'])
            .collect();
        let size = (24_000, 330);
        let drawn = coverage(&text, 240.0, size, AaMode::Analytical, TextStyle::Sharp);
        let params = TextParams {
            size_px: 240.0,
            ..TextParams::default()
        };
        let mut session = TextSession::new(vec2(5.3, 4.6), Pixel::default(), params);
        session.text = text;
        let galley = FontCatalog::new().layout(&session, FontFamily::Proportional);
        let glyphs = &galley.rows[0].glyphs;
        assert_eq!(glyphs.len(), session.text.chars().count());
        // Every glyph has ink within its advance.
        for glyph in glyphs {
            let from = (5.3 + glyph.pos.x).floor() as usize;
            let to = (5.3 + glyph.max_x()).ceil() as usize;
            let inked = drawn
                .chunks_exact(size.0 as usize)
                .any(|row| row[from..to].iter().any(|&alpha| alpha > 128));
            assert!(inked, "{:?} at {from} is missing", glyph.chr);
        }
    }

    #[test]
    fn outlines_come_from_the_fonts_egui_lays_out() {
        let mut catalog = FontCatalog::new();
        let text = "Ag.fi \u{E000}\u{25FB} مرحبا こんにちは 汉字 \u{1F600} ∑";
        for family in catalog.families.clone() {
            for size_px in [13.0, 96.0] {
                let params = TextParams {
                    family: family.clone(),
                    size_px,
                    ..TextParams::default()
                };
                let mut session = TextSession::new(Vec2::ZERO, Pixel::default(), params);
                session.text = text.to_owned();
                let font = catalog.font_family(&family);
                let galley = catalog.layout(&session, font.clone());
                let mut compared = 0;
                for glyph in galley.rows.iter().flat_map(|row| &row.glyphs) {
                    let Some(outline) = catalog.outlines.glyph(&font, glyph.chr, size_px) else {
                        continue;
                    };
                    compared += 1;
                    assert!(
                        (outline.advance - glyph.advance_width).abs() < 0.01,
                        "{family} {size_px} {:?}: {} != {}",
                        glyph.chr,
                        outline.advance,
                        glyph.advance_width
                    );
                }
                assert!(compared > 10, "{family}: {compared}");
            }
        }
    }

    #[test]
    fn zero_dimension_text_render_preview_returns_empty_without_panicking() {
        let mut catalog = FontCatalog::new();
        let mut session =
            TextSession::new(Vec2::ZERO, Pixel([255, 0, 0, 255]), TextParams::default());
        session.text = "Hello".to_owned();
        assert!(
            session
                .render_preview(
                    &mut catalog,
                    &[],
                    (0, 0),
                    None,
                    AaMode::Analytical,
                    TextStyle::Smooth,
                )
                .is_empty()
        );
    }

    /// A checksum of the pixels of text drawn in `family`.
    fn drawn(family: &str, bold: bool, aa_mode: AaMode, style: TextStyle) -> u64 {
        let mut catalog = FontCatalog::new();
        let size = (120, 40);
        let base = vec![Pixel::default(); (size.0 * size.1) as usize];
        let mut session = TextSession::new(
            vec2(3.0, 4.0),
            Pixel([200, 40, 90, 255]),
            TextParams {
                family: family.to_owned(),
                size_px: 22.0,
                bold,
                underline: true,
                ..TextParams::default()
            },
        );
        session.text = "Hamburgefonstiv 0123".to_owned();
        let pixels = session.render_preview(&mut catalog, &base, size, None, aa_mode, style);
        pixels
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, pixel| {
                pixel.0.iter().fold(hash, |hash, &byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
                })
            })
    }

    /// The bundled families draw as they did before the installed fonts were
    /// discovered (rule F1).
    #[test]
    fn bundled_families_draw_as_before() {
        let mut found = Vec::new();
        for family in [DEFAULT_FAMILY, MONOSPACE_FAMILY] {
            for bold in [false, true] {
                for aa_mode in [AaMode::Analytical, AaMode::Ssaa4x4] {
                    for style in [TextStyle::Sharp, TextStyle::Smooth] {
                        found.push(drawn(family, bold, aa_mode, style));
                    }
                }
            }
        }
        assert_eq!(found, GOLDEN_BUNDLED);
    }

    const GOLDEN_BUNDLED: [u64; 16] = [
        3750001488357648468,
        16546391022878455803,
        9094349795657510375,
        6325323132943564663,
        12898165264624965711,
        430765341525341231,
        18103255839161266114,
        595764146858100226,
        7088994988272535799,
        4943313370088218621,
        7712455209753052328,
        11406322619023860570,
        3083288596886673579,
        10985376529964600295,
        10936584445823587582,
        16223443512987756510,
    ];
}

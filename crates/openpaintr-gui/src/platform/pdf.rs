//! Shared PDF rendering for the backends that use PDF output.

use std::io::{self, Write};

use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref};

use crate::printing::{PageSpec, layout_image};

pub(crate) fn render_pdf_from_rgb(
    width: u32,
    height: u32,
    rgb: &[u8],
    dpi: (f64, f64),
    page: PageSpec,
) -> io::Result<Vec<u8>> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(rgb)?;
    let compressed = encoder.finish()?;

    let placement = layout_image((width, height), dpi, page);
    let mut pdf = Pdf::new();
    pdf.set_version(1, 4);
    let catalog_id = Ref::new(1);
    let page_tree_id = Ref::new(2);
    let page_id = Ref::new(3);
    let image_id = Ref::new(4);
    let content_id = Ref::new(5);
    pdf.catalog(catalog_id).pages(page_tree_id);
    pdf.pages(page_tree_id).kids([page_id]).count(1);
    {
        let mut pdf_page = pdf.page(page_id);
        pdf_page.media_box(Rect::new(
            0.0,
            0.0,
            page.width_pt as f32,
            page.height_pt as f32,
        ));
        pdf_page.parent(page_tree_id);
        pdf_page.contents(content_id);
        pdf_page
            .resources()
            .x_objects()
            .pair(Name(b"Im0"), image_id);
        pdf_page.finish();
    }
    {
        let mut image = pdf.image_xobject(image_id, &compressed);
        image.filter(Filter::FlateDecode);
        image.width(i32::try_from(width).unwrap_or(i32::MAX));
        image.height(i32::try_from(height).unwrap_or(i32::MAX));
        image.color_space().device_rgb();
        image.bits_per_component(8);
        image.finish();
    }
    let mut content = Content::new();
    content.save_state();
    content.transform([
        placement.width_pt as f32,
        0.0,
        0.0,
        placement.height_pt as f32,
        placement.x_pt as f32,
        placement.y_pt as f32,
    ]);
    content.x_object(Name(b"Im0"));
    content.restore_state();
    pdf.stream(content_id, &content.finish());
    Ok(pdf.finish())
}

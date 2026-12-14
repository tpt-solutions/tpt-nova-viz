// SPDX-License-Identifier: MIT OR Apache-2.0
//! The measurement report: the view as the viewport shows it, the measurements and the notes, as
//! one PDF page.
use std::path::Path;
use tpt_nova_viz_core::RgbaImage;
use tpt_nova_viz_export::{write_pdf, PdfImage, PdfPage, PdfText};

/// Page size in points (A4).
const PAGE_W: f32 = 595.0;
const PAGE_H: f32 = 842.0;
/// Width of the slice on the page, in points. Its height follows the image's aspect ratio.
const IMAGE_W: f32 = 320.0;

/// Writes a one-page PDF with `title`, `view` drawn at a fixed width, one line per measurement,
/// and one line per note. The file is written in full or not at all: the bytes are built in
/// memory first.
pub fn write_report(
    path: &Path,
    view: &RgbaImage,
    title: &str,
    lines: &[String],
    notes: &[String],
) -> Result<(), String> {
    if view.width == 0 || view.height == 0 {
        return Err("the view image is empty".into());
    }
    let image_h = IMAGE_W * view.height as f32 / view.width as f32;
    let top = PAGE_H - 60.0;
    let mut texts = vec![PdfText {
        at: [50.0, top],
        size: 16.0,
        text: title.to_string(),
    }];
    let mut y = top - 40.0;
    texts.push(PdfText {
        at: [50.0, y],
        size: 11.0,
        text: "Measurements:".into(),
    });
    y -= 18.0;
    if lines.is_empty() {
        texts.push(PdfText {
            at: [50.0, y],
            size: 11.0,
            text: "None recorded.".into(),
        });
    }
    for line in lines {
        texts.push(PdfText {
            at: [50.0, y],
            size: 11.0,
            text: line.clone(),
        });
        y -= 16.0;
    }
    y -= 18.0;
    texts.push(PdfText {
        at: [50.0, y],
        size: 11.0,
        text: "Notes:".into(),
    });
    y -= 18.0;
    if notes.is_empty() {
        texts.push(PdfText {
            at: [50.0, y],
            size: 11.0,
            text: "None placed.".into(),
        });
        y -= 16.0;
    }
    for note in notes {
        texts.push(PdfText {
            at: [50.0, y],
            size: 11.0,
            text: note.clone(),
        });
        y -= 16.0;
    }
    let image_y = (y - 20.0 - image_h).max(40.0);
    texts.push(PdfText {
        at: [50.0, image_y - 14.0],
        size: 9.0,
        text: "View as shown in the viewer.".into(),
    });
    let page = PdfPage {
        width: PAGE_W,
        height: PAGE_H,
        lines: Vec::new(),
        texts,
        images: vec![PdfImage::from_rgba(
            [50.0, image_y],
            [IMAGE_W, image_h],
            view,
        )],
    };
    std::fs::write(path, write_pdf(&page)).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_pdf_with_the_slice_and_lines() {
        let mut img = RgbaImage::new(4, 2);
        img.set(0, 0, [255, 255, 255, 255]);
        let dir = std::env::temp_dir().join("tpt-nova-viz-report-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("report.pdf");
        write_report(
            &path,
            &img,
            "Test",
            &["distance 1: 12.00 mm".into()],
            &["Note 1: thin wall at (1.00, 2.00, 3.00) model units".into()],
        )
        .unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"%PDF-1.4"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("(distance 1: 12.00 mm) Tj"));
        // Parentheses in the note are escaped in the PDF, so check the text before them.
        assert!(text.contains("Note 1: thin wall at"));
        assert!(text.contains("/Subtype /Image /Width 4 /Height 2"));
    }

    #[test]
    fn an_empty_slice_is_refused() {
        let img = RgbaImage::new(0, 0);
        let err = write_report(Path::new("unused.pdf"), &img, "t", &[], &[]).unwrap_err();
        assert!(err.contains("empty"));
    }
}

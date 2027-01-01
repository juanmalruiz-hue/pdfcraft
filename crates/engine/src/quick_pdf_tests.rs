use std::sync::Arc;
use super::*;
use crate::tests::{fixture, page_texts};

fn signed_fixture() -> (Session, DocId) {
    // Deliberately invalid dummy signature: the warning must also cover invalid signatures.
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Annots [4 0 R] >>",
        "<< /Type /Annot /Subtype /Widget /FT /Sig /T (signature) /V 5 0 R /Rect [20 20 180 60] /P 3 0 R >>",
        "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 1 2 1] /Contents <00> >>",
    ];
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        bytes.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let xref = bytes.len();
    bytes.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for offset in offsets {
        bytes.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    bytes.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).bytes());
    let mut session = Session::new();
    let id = session.open("signed.pdf", None, Arc::new(bytes), None).unwrap();
    (session, id)
}

#[test]
fn quick_pdf_mixed_geometry_colour_and_grayscale_preserve_the_source() {
    use pdfcraft_cos::{Dict, Object, Stream};
    let mut cos = pdfcraft_cos::Document::open(Arc::new(fixture(3))).unwrap();
    let pages = pdfcraft_model::pages(&cos);
    for (i, page) in pages.iter().enumerate() {
        let (w, h, rotation, unit) = [(2384, 3370, 0, 1), (841, 595, 90, 1), (333, 211, 0, 2)][i];
        let body = b"1 0 0 rg 10 10 80 40 re f 0 0 1 RG 2 w 10 70 m 90 70 l S BT /F1 14 Tf 10 100 Td (Plan) Tj ET";
        let stream = cos.add(Object::Stream(Stream::flate(Dict::new(), body)));
        cos.update_dict(page.obj, |d| {
            d.set("MediaBox", Object::Array([0, 0, w, h].map(Object::Int).to_vec()));
            d.set("Rotate", Object::Int(rotation));
            d.set("UserUnit", Object::Int(unit));
            d.set("Contents", Object::Ref(stream));
        }).unwrap();
    }
    let source = Arc::new(pdfcraft_cos::write_full(&cos, &pdfcraft_cos::SaveOptions::default()).unwrap());
    let expected: Vec<_> = pdfcraft_model::pages(&cos).iter().map(|p| p.display_size(&cos)).collect();
    let mut s = Session::new();
    let id = s.open("mixed.pdf", None, source.clone(), None).unwrap();
    let color = s.print_original_size(id).unwrap();
    let (gray, rasterized) = crate::spooler::quick_grayscale(color.clone()).unwrap();
    assert!(!rasterized, "plain coloured vector lines and text should not be rasterized");
    for (output, monochrome) in [(color, false), (gray, true)] {
        let output = Arc::new(output);
        let pdf = pdfcraft_cos::Document::open(output.clone()).unwrap();
        let sizes: Vec<_> = pdfcraft_model::pages(&pdf).iter().map(|p| p.display_size(&pdf)).collect();
        assert_eq!(sizes, expected);
        let mut renderer = pdfcraft_render::PageRenderer::new(output.clone(), Default::default());
        let rendered = renderer.render(pdfcraft_render::RenderRequest { page: 2, scale: 1.0, ..Default::default() });
        assert!(rendered.error.is_none());
        let chromatic = rendered.rgba.as_chunks::<4>().0.iter().any(|p| p[0].abs_diff(p[1]) > 5 || p[1].abs_diff(p[2]) > 5);
        assert_eq!(chromatic, !monochrome, "output has the requested colour mode");
        let mut reopened = Session::new();
        let printed_id = reopened.open("printed.pdf", None, output, None).unwrap();
        assert!(page_texts(&reopened, printed_id).iter().all(|text| text.contains("Plan")));
    }
    assert_eq!(s.get(id).unwrap().bytes.as_ref(), source.as_ref());
    assert!(!s.get(id).unwrap().dirty);
}

#[test]
fn quick_pdf_complex_inline_image_uses_strict_gray_fallback() {
    use pdfcraft_cos::{Dict, Object, Stream};
    let mut cos = pdfcraft_cos::Document::open(Arc::new(fixture(1))).unwrap();
    let page = pdfcraft_model::pages(&cos).remove(0);
    // A red one-pixel inline image. Native Convert Colours deliberately leaves inline images.
    let mut content = b"q 50 0 0 50 10 10 cm BI /W 1 /H 1 /BPC 8 /CS /RGB ID ".to_vec();
    content.extend_from_slice(&[255, 0, 0]);
    content.extend_from_slice(b" EI Q");
    let stream = cos.add(Object::Stream(Stream::flate(Dict::new(), &content)));
    cos.update_dict(page.obj, |d| d.set("Contents", Object::Ref(stream))).unwrap();
    let bytes = Arc::new(pdfcraft_cos::write_full(&cos, &pdfcraft_cos::SaveOptions::default()).unwrap());
    let mut s = Session::new();
    let id = s.open("inline.pdf", None, bytes, None).unwrap();
    let color = s.print_original_size(id).unwrap();
    let mut color_renderer = pdfcraft_render::PageRenderer::new(Arc::new(color.clone()), Default::default());
    let shot = color_renderer.render(pdfcraft_render::RenderRequest { page: 0, scale: 1.0, ..Default::default() });
    assert!(shot.error.is_none());
    assert!(shot.rgba.as_chunks::<4>().0.iter().any(|p| p[0] > p[1].saturating_add(20)));
    let (gray, rasterized) = crate::spooler::quick_grayscale(color).unwrap();
    assert!(rasterized);
    let gray = Arc::new(gray);
    let pdf = pdfcraft_cos::Document::open(gray.clone()).unwrap();
    assert_eq!(pdfcraft_model::pages(&pdf)[0].display_size(&pdf), (200.0, 300.0));
    let mut renderer = pdfcraft_render::PageRenderer::new(gray, Default::default());
    let shot = renderer.render(pdfcraft_render::RenderRequest { page: 0, scale: 1.0, ..Default::default() });
    assert!(shot.error.is_none());
    assert!(shot.rgba.as_chunks::<4>().0.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
    assert!(shot.rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 200 && p[0] < 200));
}

#[test]
fn quick_pdf_signed_original_is_unchanged_and_copy_has_no_signature_fields() {
    let (s, id) = signed_fixture();
    let doc = s.get(id).unwrap();
    assert!(doc.is_signed());
    let original = doc.bytes.clone();
    let bytes = s.print_original_size(id).unwrap();
    let output = pdfcraft_cos::Document::open(Arc::new(bytes)).unwrap();
    assert!(!pdfcraft_sign::has_signatures(&output));
    assert_eq!(s.get(id).unwrap().bytes.as_ref(), original.as_ref());
    assert!(s.get(id).unwrap().is_signed());
}

#[test]
fn quick_pdf_refuses_restricted_printing() {
    let mut s = Session::new();
    let id = s.open("fixture.pdf", None, Arc::new(fixture(1)), None).unwrap();
    let p = Protection { open_password: Some("pw".into()), permissions_password: Some("owner".into()), printing: Printing::None, ..Default::default() };
    s.apply(id, Edit::Protect(p)).unwrap();
    let saved = s.save_bytes(id).unwrap();
    let mut locked = Session::new();
    let locked_id = locked.open("locked.pdf", None, saved, Some("pw")).unwrap();
    assert_eq!(locked.print_original_size(locked_id), Err(EditError::NotPermitted("high-quality printing")));
}

#[test]
fn quick_pdf_visible_crop_with_nonzero_origin_keeps_physical_size() {
    use pdfcraft_cos::Object;
    let mut cos = pdfcraft_cos::Document::open(Arc::new(fixture(1))).unwrap();
    let page = pdfcraft_model::pages(&cos).remove(0);
    cos.update_dict(page.obj, |d| {
        d.set("MediaBox", Object::Array([0, 0, 500, 700].map(Object::Int).to_vec()));
        d.set("CropBox", Object::Array([10, 20, 410, 620].map(Object::Int).to_vec()));
        d.set("Rotate", Object::Int(90));
        d.set("UserUnit", Object::Int(2));
    }).unwrap();
    let original = Arc::new(pdfcraft_cos::write_full(&cos, &pdfcraft_cos::SaveOptions::default()).unwrap());
    let mut s = Session::new();
    let id = s.open("cropped.pdf", None, original.clone(), None).unwrap();
    let bytes = s.print_original_size(id).unwrap();
    let output = pdfcraft_cos::Document::open(Arc::new(bytes)).unwrap();
    assert_eq!(pdfcraft_model::pages(&output)[0].display_size(&output), (1200.0, 800.0));
    assert_eq!(s.get(id).unwrap().bytes.as_ref(), original.as_ref());
}

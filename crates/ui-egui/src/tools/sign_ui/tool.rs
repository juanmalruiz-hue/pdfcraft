//! The Digitally sign and Certify (visible signature) page tool: drag a rectangle on a page.

use craft::behavior::{CancelReason, Cursor, CursorIcon};
use craft::pages::ui::PlacedPage;
use craft::ui::canvas::{CanvasTool, ToolAction, ToolContext, ToolPath, ToolPointer};
use craft::ui::primitives::{DocRun, DocText, Draw};
use craft::ui::fonts::FontRef;
use craft::ui::style::DataColor;
use egui::{Color32, Pos2, Rect, pos2, vec2};
use super::{PreparedSign, SignGraphic, dialog::preview_details, sign};
use pdfcraft_render::DocInfo;

use crate::canvas::{PageBoxDrag, PageXform};

/// The least side, in screen points, of a drawn signature area.
const LEAST_SIDE: f32 = 8.0;

/// Drags a signature rectangle on one page. The rectangle of a finished drag is taken with
/// [`SignAreaTool::finished`], in user space of its page.
pub(crate) struct SignAreaTool<'a> {
    /// The session's drag, kept from the press to the release.
    drag: &'a mut PageBoxDrag,
    /// Certify (DocMDP) rather than sign: names the command that takes the same numbers.
    certify: bool,
    placed: &'a [PlacedPage],
    /// The view's rotation, in degrees clockwise.
    rotation: u16,
    info: &'a DocInfo,
    drawn: Option<(usize, [f64; 4])>,
    preview: Option<&'a PreparedSign>,
}

impl<'a> SignAreaTool<'a> {
    /// A tool over the placed pages that draws the area for a certification when `certify`, for a
    /// signature otherwise, with its rectangle in `drag`.
    pub(crate) fn new(certify: bool, drag: &'a mut PageBoxDrag, placed: &'a [PlacedPage], rotation: u16, info: &'a DocInfo) -> Self {
        Self { drag, certify, placed, rotation, info, drawn: None, preview: None }
    }

    pub(crate) fn preview(mut self, preview: Option<&'a PreparedSign>) -> Self {
        self.preview = preview;
        self
    }

    fn paint_preview(&self, draw: &Draw<'_>, cx: &ToolContext<'_>) {
        let Some(prepared) = self.preview else { return };
        // A small floating preview before press; then the actual dragged rectangle.
        let (placed, rect) = if let (Some((_, rect)), Some(page)) = (self.drag.current(), self.drag.current_page()) {
            let Some(placed) = self.placed.iter().find(|p| p.page == page) else { return };
            (placed, rect)
        } else {
            let Some(p) = cx.pointer.map(|p| p.pos) else { return };
            let Some(placed) = self.placed_at(p) else { return };
            let size = if prepared.draft.layout.composition == 2 { vec2(92.0, 100.0) } else { vec2(165.0, 48.0) };
            (placed, Rect::from_min_size(p + vec2(2.0, 2.0), size).intersect(placed.rect))
        };
        if rect.width() < 3.0 || rect.height() < 3.0 { return; }
        let (Some(a), Some(b)) = (self.to_user(placed, rect.left_top()), self.to_user(placed, rect.right_bottom())) else { return };
        let (mut w, mut h) = ((a[0]-b[0]).abs(), (a[1]-b[1]).abs());
        if let Some(page) = self.info.pages.get(placed.page) {
            if page.rotation % 180 != 0 { std::mem::swap(&mut w, &mut h); }
        }
        // A manually rotated view is not the intrinsic PDF rotation; use its current
        // physical dimensions to keep the floating preview useful.
        if self.rotation % 180 != 0 { std::mem::swap(&mut w, &mut h); }
        if w <= 1.0 || h <= 1.0 { return; }
        let sx = f64::from(rect.width()) / w;
        let sy = f64::from(rect.height()) / h;
        let d = &prepared.draft;
        let lines = preview_details(d, &prepared.name, &prepared.date);
        let image = match &d.graphic { SignGraphic::Image(im) => Some(im), _ => None };
        let unicode = lines.iter().any(|l| pdfcraft_fonts::first_undrawable(l).is_some()) ||
            (d.layout.composition != 0 && pdfcraft_fonts::first_undrawable(&prepared.name).is_some());
        let composed = sign::graphic::compose_appearance(w, h, d.layout.text_layout(), &prepared.name, &lines, image.is_some(), unicode);
        draw.clipped(rect, |draw| {
            if let (Some(image), Some(area)) = (image, composed.graphic_area) {
                let [x, y, iw, ih] = d.layout.placement().image_rect(area, image.width(), image.height());
                let image_rect = Rect::from_min_size(pos2(rect.min.x + (x * sx) as f32, rect.max.y - ((y + ih) * sy) as f32),
                    vec2((iw * sx) as f32, (ih * sy) as f32));
                let tex = draw.cached_texture(("prepared-signature", prepared.image_hash), || egui::ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize], image.rgba()));
                draw.faded(f32::from(d.layout.opacity) / 100.0, |draw| {
                    draw.texture(image_rect, tex, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
                });
            }
            for line in composed.lines {
                let at = pos2(rect.min.x + (line.x * sx) as f32, rect.max.y - ((line.baseline + line.size * 0.9) * sy) as f32);
                // The exact PDF wrapping is computed above; the available screen face can differ slightly.
                let runs = [DocRun::new(line.text.as_str(), FontRef::proportional(), (line.size * sy) as f32, DataColor::new(Color32::BLACK))];
                draw.doc(Rect::from_min_size(at, vec2(rect.width(), (line.size * sy * 1.2) as f32)), &DocText::new(&runs));
            }
        });
    }

    /// The (page, user-space rectangle) a drag finished with since the last call, once.
    pub(crate) fn finished(&mut self) -> Option<(usize, [f64; 4])> {
        self.drawn.take()
    }

    fn placed_at(&self, p: Pos2) -> Option<&'a PlacedPage> {
        self.placed.iter().find(|placed| placed.rect.contains(p))
    }

    /// A screen point of `placed` in the page's user space.
    fn to_user(&self, placed: &PlacedPage, p: Pos2) -> Option<[f64; 2]> {
        let page = self.info.pages.get(placed.page)?;
        let (vx, vy) = PageXform::of(placed, self.rotation, (page.width, page.height)).screen_to_view(p);
        let u = page.view_to_user(vx, vy);
        Some([f64::from(u[0]), f64::from(u[1])])
    }
}

impl CanvasTool for SignAreaTool<'_> {
    fn press(&mut self, pointer: &ToolPointer, _cx: &mut ToolContext<'_>) -> ToolAction {
        match self.placed_at(pointer.pos) {
            Some(placed) if self.drag.press(placed, pointer.pos) => ToolAction::Claimed,
            _ => ToolAction::Ignored,
        }
    }

    fn drag(&mut self, pointer: &ToolPointer, _cx: &mut ToolContext<'_>) {
        self.drag.drag(pointer.pos);
    }

    fn release(&mut self, pointer: &ToolPointer, _cx: &mut ToolContext<'_>) {
        self.drag.drag(pointer.pos);
        // A click with no drag leaves nothing drawn: `release` gives none under the least side.
        let Some((page, rect)) = self.drag.release(LEAST_SIDE) else { return };
        let Some(placed) = self.placed.iter().find(|p| p.page == page) else { return };
        let (Some(a), Some(b)) = (self.to_user(placed, rect.left_top()), self.to_user(placed, rect.right_bottom())) else { return };
        self.drawn = Some((page, [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]));
    }

    fn cancel(&mut self, _reason: CancelReason, _cx: &mut ToolContext<'_>) {
        self.drag.cancel();
    }

    fn paint(&self, draw: &Draw<'_>, cx: &ToolContext<'_>) {
        self.paint_preview(draw, cx);
        self.drag.paint(cx);
    }

    fn cursor(&self, cx: &ToolContext<'_>) -> Cursor {
        match cx.pointer {
            Some(p) if self.placed_at(p.pos).is_some() => Cursor::System(CursorIcon::Crosshair),
            _ => Cursor::System(CursorIcon::Default),
        }
    }

    fn command_form(&self) -> ToolPath {
        ToolPath::Command(if self.certify { "the Certify command" } else { "the Digitally Sign command" })
    }
}

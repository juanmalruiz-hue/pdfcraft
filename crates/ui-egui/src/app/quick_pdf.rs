//! One-click virtual printing. The source session and its settings are never written.
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use craft::ui::dialog::{PromptChoice, StandardPrompt};
use pdfcraft_engine::DocId;

use crate::PdfCraftApp;

impl PdfCraftApp {
    pub(crate) fn start_quick_pdf(&mut self, gray: bool) {
        let Some((_, id)) = self.active_ids() else { return };
        let Some(doc) = self.session.get(id) else { return };
        if doc.path.as_deref().is_none_or(|p| !is_pdf_path(Path::new(p))) {
            self.notify("Guarde primero el documento como PDF en una carpeta local.");
            return;
        }
        let revision = doc.edit_generation();
        if doc.is_signed() {
            let prompt = StandardPrompt::custom(
                "El PDF contiene firmas digitales. La copia impresa no conservará su validez criptográfica; el original no se modificará.",
            )
            .title("¿Generar una copia sin firmas digitales válidas?")
            .button(PromptChoice::Proceed, "Generar copia")
            .button(PromptChoice::Cancel, "Cancelar")
            .default_choice(PromptChoice::Cancel)
            .instance("quick-pdf-signatures");
            let dialog = self.dialogs.open(prompt);
            self.prompts.quick_pdf = Some((dialog, id, revision, gray));
        } else {
            self.finish_quick_pdf(id, revision, gray);
        }
    }

    pub(crate) fn finish_quick_pdf(&mut self, id: DocId, revision: u64, gray: bool) {
        let Some(doc) = self.session.get(id) else { return };
        if doc.edit_generation() != revision {
            self.notify("El documento ha cambiado; vuelva a pulsar el botón PDF.");
            return;
        }
        let Some(path) = doc.path.clone() else { return };
        let output = (|| -> Result<(PathBuf, bool), String> {
            let bytes = self.session.print_original_size(id).map_err(|e| e.to_string())?;
            let (bytes, rasterized) = if gray {
                pdfcraft_engine::spooler::quick_grayscale(bytes)?
            } else {
                (bytes, false)
            };
            let output = write_unique(Path::new(&path), gray, &bytes).map_err(|e| e.to_string())?;
            Ok((output, rasterized))
        })();
        match output {
            Ok((path, rasterized)) => {
                self.open_path(&path.to_string_lossy());
                if rasterized {
                    self.notify("PDF B/N generado. Contenido complejo rasterizado; dimensiones de página conservadas.");
                } else {
                    self.notify(format!("PDF generado: {}", path.display()));
                }
            }
            Err(error) => self.notify(format!("No se ha generado el PDF: {error}")),
        }
    }
}

fn is_pdf_path(path: &Path) -> bool {
    path.file_stem().is_some() && path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Creation is exclusive (including filesystem races); neither the original nor existing
/// results are ever overwritten. A failed write removes only the newly created partial file.
fn write_unique(source: &Path, gray: bool, bytes: &[u8]) -> io::Result<PathBuf> {
    if !is_pdf_path(source) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "El documento no tiene una ruta PDF."));
    }
    let stem = source.file_stem().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Nombre de archivo no válido"))?;
    let suffix = if gray { "_BN" } else { "_COLOR" };
    for number in 1..=9999 {
        let mut name = stem.to_os_string();
        name.push(suffix);
        if number > 1 {
            name.push(format!("_{number}"));
        }
        name.push(".pdf");
        let path = source.with_file_name(name);
        let mut file = match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let result = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        if let Err(error) = result {
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
        return Ok(path);
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "No hay un nombre de salida disponible."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_pdf_names_never_overwrite_original_or_previous_output() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("Plano estación.PDF");
        std::fs::write(&original, b"original").unwrap();
        let first = write_unique(&original, true, b"first").unwrap();
        let second = write_unique(&original, true, b"second").unwrap();
        let color = write_unique(&original, false, b"color").unwrap();
        assert_eq!(first, dir.path().join("Plano estación_BN.pdf"));
        assert_eq!(second, dir.path().join("Plano estación_BN_2.pdf"));
        assert_eq!(color, dir.path().join("Plano estación_COLOR.pdf"));
        assert_eq!(std::fs::read(original).unwrap(), b"original");
        assert_eq!(std::fs::read(first).unwrap(), b"first");
        assert_eq!(std::fs::read(second).unwrap(), b"second");
    }
}

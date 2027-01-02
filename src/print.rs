//! Imprimir con el diálogo del sistema: papel, copias, intervalo y diapositivas por hoja son
//! suyos. No se manda el PDF del motor, como hace Leaf, porque sus páginas miden lo que la
//! diapositiva y hay que dibujarlas todas antes de elegir cuáles se imprimen.
use std::{rc::Rc, sync::Arc};

use deckcraft_engine::{
    model::Presentation,
    render::{RenderOpts, render_slide},
};
use gtk::{cairo, gio, glib, prelude::*};

use crate::{drawing, engine, t, tab::Tab};

const DPI: f64 = 300.0;

/// Las diapositivas que se imprimen: todas menos las ocultas, como al presentar y en el PDF.
pub fn visible(doc: &Presentation) -> Vec<usize> {
    (0..doc.slides.len())
        .filter(|i| !doc.slides[*i].hidden)
        .collect()
}

/// El hueco de la diapositiva en la hoja: entera, centrada y sin deformar.
fn fit(slide: (f64, f64), sheet: (f64, f64)) -> (f64, f64, f64) {
    let scale = (sheet.0 / slide.0).min(sheet.1 / slide.1);
    (
        (sheet.0 - slide.0 * scale) / 2.0,
        (sheet.1 - slide.1 * scale) / 2.0,
        scale,
    )
}

/// Los píxeles de una diapositiva como los pide cairo, dibujados fuera del hilo de la interfaz.
async fn pixels(doc: Arc<Presentation>, slide: usize, scale: f64) -> Option<(Vec<u8>, i32, i32)> {
    gio::spawn_blocking(move || {
        let opts = RenderOpts {
            scale,
            threads: drawing::threads(),
            ..Default::default()
        };
        let mut image = render_slide(&doc, slide, &opts);
        for pixel in image.pixels.as_chunks_mut::<4>().0 {
            *pixel = u32::from_be_bytes([pixel[3], pixel[0], pixel[1], pixel[2]]).to_ne_bytes();
        }
        (image.pixels, image.width as i32, image.height as i32)
    })
    .await
    .ok()
}

fn paint(
    cr: &cairo::Context,
    (data, width, height): (Vec<u8>, i32, i32),
    (x, y, w, h): (f64, f64, f64, f64),
) -> Result<(), cairo::Error> {
    let surface = cairo::ImageSurface::create_for_data(
        data,
        cairo::Format::ARgb32,
        width,
        height,
        width * 4,
    )?;
    cr.save()?;
    cr.translate(x, y);
    cr.scale(w / f64::from(width), h / f64::from(height));
    cr.set_source_surface(&surface, 0.0, 0.0)?;
    cr.paint()?;
    cr.restore()
}

/// El borde de la diapositiva cuando hay varias en la hoja: las de fondo blanco se confundirían.
fn frame(
    cr: &cairo::Context,
    (x, y, w, h): (f64, f64, f64, f64),
    shrink: f64,
) -> Result<(), cairo::Error> {
    cr.save()?;
    cr.set_source_rgb(0.6, 0.6, 0.6);
    cr.set_line_width(0.5 / shrink.max(0.01));
    cr.rectangle(x, y, w, h);
    cr.stroke()?;
    cr.restore()
}

fn failed(tab: Option<&Tab>, error: &str) {
    eprintln!("petal: {error}");
    if let Some(tab) = tab {
        tab.toast(t!("Could not print"));
    }
}

pub fn start(parent: &adw::ApplicationWindow, tab: &Rc<Tab>) {
    let Some((doc, current)) = engine::read(tab.uid.get(), |d| (d.doc.clone(), d.selection.slide))
    else {
        return;
    };
    let slides = visible(&doc);
    if slides.is_empty() {
        tab.toast(t!("All the slides are hidden"));
        return;
    }
    let size = (
        doc.slide_size.width.max(1.0),
        doc.slide_size.height.max(1.0),
    );
    let page = gtk::PageSetup::new();
    page.set_orientation(if size.0 > size.1 {
        gtk::PageOrientation::Landscape
    } else {
        gtk::PageOrientation::Portrait
    });
    let operation = gtk::PrintOperation::new();
    operation.set_job_name(&tab.stem());
    operation.set_default_page_setup(Some(&page));
    operation.set_embed_page_setup(true);
    operation.set_unit(gtk::Unit::Points);
    operation.set_n_pages(slides.len() as i32);
    if let Some(position) = slides.iter().position(|i| *i == current) {
        operation.set_current_page(position as i32);
    }
    operation.set_show_progress(true);
    operation.set_allow_async(true);
    // Si se cierra la pestaña a medias, la copia del documento se sigue imprimiendo.
    let shown = Rc::downgrade(tab);
    operation.connect_draw_page(move |operation, context, number| {
        let Some(slide) = slides.get(number as usize).copied() else {
            return;
        };
        let cr = context.cairo_context();
        let (x, y, scale) = fit(size, (context.width(), context.height()));
        // Con varias diapositivas por hoja, GTK encoge el dibujo: no hacen falta tantos píxeles.
        let shrink = cr
            .user_to_device_distance(1.0, 0.0)
            .map_or(1.0, |(a, b)| a.hypot(b));
        let resolution = scale * shrink * DPI / 72.0;
        let several = operation
            .print_settings()
            .is_some_and(|s| s.number_up() > 1);
        operation.set_defer_drawing();
        let (doc, operation, tab) = (doc.clone(), operation.clone(), shown.clone());
        glib::spawn_future_local(async move {
            let image = pixels(doc, slide, resolution).await;
            // Si se canceló mientras tanto, GTK ya no espera esta página.
            if operation.is_finished() {
                return;
            }
            let place = (x, y, size.0 * scale, size.1 * scale);
            let error = match image {
                Some(image) => paint(&cr, image, place)
                    .and_then(|()| {
                        if several {
                            frame(&cr, place, shrink)?;
                        }
                        Ok(())
                    })
                    .err()
                    .map(|e| e.to_string()),
                None => Some(format!("no se pudo dibujar la diapositiva {}", slide + 1)),
            };
            if let Some(error) = error {
                // Mejor no imprimir que gastar papel en una presentación incompleta.
                failed(tab.upgrade().as_deref(), &error);
                operation.cancel();
            }
            operation.draw_page_finish();
        });
    });
    // La aplicación sigue viva hasta entregar el trabajo, aunque se cierre la ventana.
    let hold = std::cell::RefCell::new(parent.application().map(|app| app.hold()));
    operation.connect_done(glib::clone!(
        #[weak]
        tab,
        move |operation, result| {
            hold.take();
            match result {
                gtk::PrintOperationResult::Apply => tab.toast(t!("Presentation sent to print")),
                gtk::PrintOperationResult::Error => {
                    failed(
                        Some(&tab),
                        &format!("impresión: {}", operation.status_string()),
                    );
                }
                _ => {}
            }
        }
    ));
    if let Err(error) = operation.run(gtk::PrintOperationAction::PrintDialog, Some(parent)) {
        failed(Some(tab), error.message());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slides_fit_the_sheet() {
        // Panorámica en A4 apaisado: llena el ancho y queda centrada en alto.
        let (x, y, scale) = fit((960.0, 540.0), (800.0, 560.0));
        assert!(x.abs() < 1e-9 && (y - 55.0).abs() < 1e-9 && (scale * 960.0 - 800.0).abs() < 1e-9);
        // 4:3 en la misma hoja: llena el alto.
        let (x, y, scale) = fit((720.0, 540.0), (800.0, 540.0));
        assert_eq!((x, y, scale), (40.0, 0.0, 1.0));
    }

    #[test]
    fn hidden_slides_are_not_printed() {
        let mut doc = Presentation::default();
        let mut hidden = (*doc.slides[0]).clone();
        hidden.hidden = true;
        doc.slides.push(Arc::new(hidden));
        doc.slides.push(doc.slides[0].clone());
        assert_eq!(visible(&doc), [0, 2]);
    }
}

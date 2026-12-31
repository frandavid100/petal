//! Con qué se dibuja: si hay tarjeta gráfica, con ella; si no, sin cargar OpenGL. Viene de Leaf.
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

static WITHOUT_CARD: AtomicBool = AtomicBool::new(false);

/// ¿Dibuja GTK por sí mismo? Entonces las imágenes van como él las guarda (`in_own_order`).
pub fn without_card() -> bool {
    WITHOUT_CARD.load(Relaxed)
}

/// Pasa de RGBA a BGRA, el orden que usa GTK sin OpenGL: si no, las convierte cada vez que las
/// dibuja, que es lo que más gasta al presentar.
pub fn in_own_order(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
}

/// Donde no hay tarjeta gráfica, dibuja GTK por sí mismo y OpenGL no se carga. Lo que el usuario
/// haya puesto en estas variables se respeta. Va antes de iniciar GTK.
pub fn choose() {
    let set = |name| std::env::var_os(name).is_some();
    if !cfg!(target_os = "linux") || ["GDK_DEBUG", "GDK_DISABLE", "GDK_GL"].into_iter().any(set) {
        return;
    }
    let software = match std::env::var_os("GSK_RENDERER") {
        Some(chosen) => chosen == "cairo",
        None => !has_card(Path::new("/dev"), Path::new("/sys")),
    };
    if !software {
        return;
    }
    WITHOUT_CARD.store(true, Relaxed);
    let (name, value) = if gtk::minor_version() >= 16 {
        ("GDK_DISABLE", "gl,vulkan")
    } else {
        ("GDK_DEBUG", "gl-disable,vulkan-disable")
    };
    // SAFETY: es lo primero que hace `main`, cuando aún no hay otros hilos.
    unsafe {
        std::env::set_var("GSK_RENDERER", "cairo");
        std::env::set_var(name, value);
    }
}

/// El estilo cuando dibuja GTK por sí mismo. Al redibujar solo lo que hay bajo una sombra, sin tocar
/// lo que la echa, GTK no la pinta (`gsk_outset_shadow_node_draw`). Aquí las barras llevan la línea
/// dentro, como en Stem, y las miniaturas un contorno, que no es una sombra. Redibujar siempre la
/// ventana entera (`GSK_DEBUG=full-redraw`) también lo arregla, pero gasta más.
pub const STYLE: &str = "
toolbarview > .top-bar.raised { box-shadow: inset 0 -1px @headerbar_shade_color; }
toolbarview > .bottom-bar.raised { box-shadow: inset 0 1px @headerbar_shade_color; }
.slide-thumbnail, .posy-thumbnail {
  box-shadow: none;
  outline: 1px solid alpha(black, 0.15);
  outline-offset: 0;
}
.slides > row:selected .slide-thumbnail { box-shadow: none; outline: 3px solid @accent_bg_color; }
";

/// ¿Ofrece el sistema una tarjeta gráfica, en `dev` (`/dev`) y `sys` (`/sys`)? Sin ella, OpenGL
/// se calcula en el procesador: solo cargarlo ocupa más de 80 MB.
fn has_card(dev: &Path, sys: &Path) -> bool {
    // Los controladores que no usan la interfaz común del núcleo.
    let own = [
        "nvidiactl",
        "nvidia0",
        "dxg",
        "kgsl-3d0",
        "mali0",
        "pvr_sync",
    ];
    own.iter().any(|name| dev.join(name).exists()) || common_card(dev, sys)
}

fn common_card(dev: &Path, sys: &Path) -> bool {
    let Ok(nodes) = std::fs::read_dir(dev.join("dri")) else {
        return false;
    };
    nodes
        .flatten()
        .filter(|node| node.file_name().to_string_lossy().starts_with("renderD"))
        .any(|node| {
            let device = sys.join("class/drm").join(node.file_name()).join("device");
            let driver = std::fs::read_link(device.join("driver")).unwrap_or_default();
            !driver.to_string_lossy().contains("virtio") || virtual_card_draws(sys)
        })
}

/// La pantalla de una máquina virtual parece una tarjeta aunque el equipo no le preste ninguna:
/// lo dice la primera de sus características.
fn virtual_card_draws(sys: &Path) -> bool {
    let Ok(cards) = std::fs::read_dir(sys.join("bus/virtio/drivers/virtio_gpu")) else {
        return true;
    };
    let features: Vec<String> = cards
        .flatten()
        .filter_map(|card| std::fs::read_to_string(card.path().join("features")).ok())
        .collect();
    features.is_empty() || features.iter().any(|f| f.starts_with('1'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_order_swaps_red_and_blue() {
        let mut pixels = [1, 2, 3, 4, 5, 6, 7, 8];
        in_own_order(&mut pixels);
        assert_eq!(pixels, [3, 2, 1, 4, 7, 6, 5, 8]);
    }

    #[test]
    fn a_virtual_screen_without_acceleration_is_no_card() {
        let root = std::env::temp_dir().join(format!("petal-graphics-{}", std::process::id()));
        let (dev, sys) = (root.join("dev"), root.join("sys"));
        std::fs::create_dir_all(dev.join("dri")).unwrap();
        std::fs::write(dev.join("dri/card0"), "").unwrap();
        assert!(!has_card(&dev, &sys), "una pantalla sola no dibuja");
        std::fs::write(dev.join("dri/renderD128"), "").unwrap();
        assert!(has_card(&dev, &sys), "una tarjeta desconocida cuenta");

        #[cfg(unix)]
        {
            let card = sys.join("bus/virtio/drivers/virtio_gpu/virtio0");
            std::fs::create_dir_all(&card).unwrap();
            let device = sys.join("class/drm/renderD128/device");
            std::fs::create_dir_all(&device).unwrap();
            std::os::unix::fs::symlink("../drivers/virtio-pci", device.join("driver")).unwrap();
            for (features, draws) in [("0110", false), ("1110", true)] {
                std::fs::write(card.join("features"), features).unwrap();
                assert_eq!(has_card(&dev, &sys), draws, "{features}");
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

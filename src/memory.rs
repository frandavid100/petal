//! Cuándo devuelve glibc la memoria de las imágenes grandes.
//!
//! Al borrar la primera, glibc deja de darles memoria aparte y se queda con la de cada hilo por si
//! hace falta otra. Así se dibuja antes, pero al abrir un archivo lo que sobraba dependía de qué
//! hilo acabara el último: con el mismo, unas veces 113 MiB y otras 149. Aquí se abre devolviendo
//! todo, se trabaja como propone glibc, y al descansar se devuelve lo que sobra.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod glibc {
    use crate::drawing;
    use gtk::glib;
    use std::{
        cell::Cell,
        ffi::c_void,
        hint::black_box,
        time::{Duration, Instant},
    };

    const TRIM_THRESHOLD: i32 = -1;
    const MMAP_THRESHOLD: i32 = -3;
    const LOW: i32 = 256 * 1024;
    /// El mayor que admite glibc.
    const HIGH: i32 = 32 * 1024 * 1024;
    const REST: Duration = Duration::from_secs(2);

    unsafe extern "C" {
        fn mallopt(param: i32, value: i32) -> i32;
        fn malloc_trim(pad: usize) -> i32;
        fn malloc(size: usize) -> *mut c_void;
        fn free(pointer: *mut c_void);
    }

    thread_local! {
        static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
        static OPENING: Cell<u32> = const { Cell::new(0) };
    }

    fn set(mmap: i32, trim: i32) {
        // SAFETY: solo cambia dos ajustes, con valores que glibc admite y desde cualquier hilo.
        unsafe {
            mallopt(MMAP_THRESHOLD, mmap);
            mallopt(TRIM_THRESHOLD, trim);
        }
    }

    /// Cada imagen grande, en su propia memoria. Lo primero de todo, y al abrir un archivo.
    pub fn start() {
        set(LOW, LOW);
    }

    /// Se está abriendo un archivo, hasta que se suelte.
    pub struct Opening(());

    pub fn opening() -> Opening {
        start();
        OPENING.set(OPENING.get() + 1);
        Opening(())
    }

    impl Drop for Opening {
        fn drop(&mut self) {
            OPENING.set(OPENING.get() - 1);
            used();
        }
    }

    /// Se ha dibujado algo. Tras un rato sin dibujar nada más, se devuelve lo que sobra.
    pub fn used() {
        if LAST.replace(Some(Instant::now())).is_none() {
            wait(REST);
        }
    }

    fn wait(time: Duration) {
        glib::timeout_add_local_once(time, || {
            let Some(last) = LAST.get() else { return };
            if OPENING.get() > 0 {
                return wait(REST);
            }
            match REST.checked_sub(last.elapsed()) {
                Some(left) if !left.is_zero() => wait(left),
                _ => {
                    LAST.set(None);
                    rest();
                }
            }
        });
    }

    fn rest() {
        set(HIGH, LOW);
        glib::spawn_future_local(async {
            drawing::in_each_lane(give_back).await;
            // SAFETY: sin requisitos, desde cualquier hilo.
            let _ = gtk::gio::spawn_blocking(|| unsafe { malloc_trim(0) }).await;
            if LAST.get().is_none() && OPENING.get() == 0 {
                set(HIGH, 2 * HIGH);
            }
        });
    }

    /// `malloc_trim` no llega al final de la memoria de cada hilo: se recorta al borrar en él algo
    /// de más de 64 KB.
    fn give_back() {
        // SAFETY: se borra lo que se acaba de pedir; `free` admite un puntero nulo.
        unsafe { free(black_box(malloc(128 * 1024))) }
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub use glibc::{opening, start, used};

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
mod other {
    pub struct Opening;
    pub fn start() {}
    pub fn opening() -> Opening {
        Opening
    }
    pub fn used() {}
}
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub use other::{opening, start, used};

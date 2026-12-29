//! Movimiento suave del cursor de texto y de la celda en la que se escribe, como en Leaf. Es solo
//! lo que se ve: la selección del motor cambia al instante.
use deckcraft_engine::geom::Point;

const DURATION: f64 = 100_000.0;
const FADE: f64 = 100_000.0;

/// Unos puntos que van a su destino en 100 ms. `P` es el sitio al que pertenecen: al cambiar de
/// objeto o de diapositiva saltan, para no cruzar por encima de lo demás.
pub struct Motion<P, const N: usize> {
    target: Option<(P, [Point; N])>,
    from: Option<[Point; N]>,
    start: i64,
}

impl<P, const N: usize> Default for Motion<P, N> {
    fn default() -> Self {
        Self {
            target: None,
            from: None,
            start: 0,
        }
    }
}

impl<P: PartialEq, const N: usize> Motion<P, N> {
    pub fn is_moving(&self) -> bool {
        self.from.is_some()
    }

    /// Fija el destino y devuelve dónde se dibuja ahora. Un destino nuevo a medio camino sale de
    /// lo que se ve en ese momento.
    pub fn go(
        &mut self,
        target: Option<(P, [Point; N])>,
        now: i64,
        animate: bool,
    ) -> Option<[Point; N]> {
        if self.target != target {
            let shown = self.shown(now);
            self.from = match (&self.target, &target) {
                (Some((old, _)), Some((new, _))) if old == new => shown,
                _ => None,
            };
            self.start = now;
            self.target = target;
        }
        if !animate || (now - self.start) as f64 >= DURATION {
            self.from = None;
        }
        self.shown(now)
    }

    fn shown(&self, now: i64) -> Option<[Point; N]> {
        let to = self.target.as_ref()?.1;
        let Some(from) = self.from else {
            return Some(to);
        };
        let t = ((now - self.start) as f64 / DURATION).clamp(0.0, 1.0);
        let t = 1.0 - (1.0 - t).powi(3);
        Some(std::array::from_fn(|i| from[i].lerp(to[i], t)))
    }
}

/// Opacidad del cursor cuando han pasado `since` microsegundos desde la última pulsación.
pub fn blink(since: i64, period: i64) -> f64 {
    let half = (period / 2).max(FADE as i64);
    let since = since.max(0);
    let done = ((since % half) as f64 / FADE).min(1.0);
    match since / half {
        0 => 1.0,
        n if n % 2 == 1 => 1.0 - done,
        _ => done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(place: u8, x: f64) -> Option<(u8, [Point; 1])> {
        Some((place, [Point::new(x, 0.0)]))
    }

    #[test]
    fn moves_from_what_is_seen() {
        let mut m = Motion::default();
        let x = |p: Option<[Point; 1]>| p.unwrap()[0].x;
        assert_eq!(x(m.go(at(1, 10.0), 0, true)), 10.0);
        assert_eq!(x(m.go(at(1, 30.0), 10, true)), 10.0);
        let half = x(m.go(at(1, 30.0), 50_010, true));
        assert!(half > 10.0 && half < 30.0);
        assert_eq!(x(m.go(at(1, 40.0), 50_010, true)), half);
        assert_eq!(x(m.go(at(1, 40.0), 150_010, true)), 40.0);
        assert!(!m.is_moving());
    }

    #[test]
    fn jumps_between_shapes_and_without_animations() {
        let mut m = Motion::default();
        m.go(at(1, 10.0), 0, true);
        assert_eq!(m.go(at(2, 30.0), 1, true).unwrap()[0].x, 30.0);
        assert_eq!(m.go(at(2, 50.0), 2, false).unwrap()[0].x, 50.0);
        assert!(m.go(None, 3, true).is_none());
        assert!(!m.is_moving());
    }

    #[test]
    fn blinks_with_a_fade() {
        assert_eq!(blink(499_999, 1_000_000), 1.0);
        assert!((blink(550_000, 1_000_000) - 0.5).abs() < 0.001);
        assert_eq!(blink(700_000, 1_000_000), 0.0);
        assert!((blink(1_050_000, 1_000_000) - 0.5).abs() < 0.001);
    }
}

//! Qué hay debajo del puntero al presentar. Las reglas del clic son las del motor
//! (`deckcraft-anim`): manda el objeto visible que está más arriba, y donde no hay nada que haga
//! algo, se avanza.
use deckcraft_anim::{AnimState, HitShape, Sequence, ShowState, StepStamp, Timeline, TriggerPlay};
use deckcraft_engine::{
    geom::Point,
    model::{
        AnimClass, Presentation, ShapeId,
        text::{Action, Hyperlink},
    },
    render::Placed,
};

use crate::show::Look;

/// Cómo van las animaciones que empiezan al pulsar un objeto.
#[derive(Clone, Default)]
pub struct Triggers {
    pub plays: Vec<TriggerPlay>,
    pub stamps: Vec<StepStamp>,
}

impl Triggers {
    pub fn of(state: &ShowState) -> Self {
        Self {
            plays: state.trigger_plays(),
            stamps: state.trigger_stamps(),
        }
    }

    pub fn state(
        &self,
        timeline: &Timeline,
        (shape, paragraph): (ShapeId, Option<usize>),
        (step, t): (usize, f64),
    ) -> AnimState {
        timeline.state_ordered(shape, paragraph, step, t, &self.plays, &self.stamps)
    }
}

pub enum Pick {
    /// Un enlace, del texto o del objeto.
    Link(Hyperlink),
    /// Un objeto que empieza una animación.
    Shape,
    /// Un vídeo o un sonido.
    Clip(ShapeId),
    Nothing,
}

pub struct Under {
    pub shapes: Vec<HitShape>,
    top: Option<usize>,
    shown: Vec<bool>,
    pub pick: Pick,
}

impl Under {
    /// El objeto que está más arriba.
    pub fn top(&self) -> Option<ShapeId> {
        self.top.map(|i| self.shapes[i].id)
    }

    pub fn shows(&self, id: ShapeId) -> bool {
        let at = self.shapes.iter().position(|h| h.id == id);
        at.is_none_or(|i| self.shown[i])
    }
}

/// Lo que hay en `at`, en puntos de la diapositiva, a los `t` segundos del paso en curso.
pub fn under(
    doc: &Presentation,
    placed: &Placed,
    timeline: &Timeline,
    show: &ShowState,
    t: f64,
    at: Point,
    look: &Look,
) -> Under {
    let triggers = Triggers::of(show);
    // El punto, visto desde cada objeto: puede haberse movido, girado o cambiado de tamaño.
    let states: Vec<AnimState> = placed
        .shapes
        .iter()
        .map(|s| triggers.state(timeline, (s.id, None), (show.step, t)))
        .collect();
    let local = |i: usize| unmove(at, placed.shapes[i].rect.center(), &states[i]);
    let shapes = placed.shapes.iter().enumerate().map(|(i, s)| HitShape {
        id: s.id,
        parent: s.parent,
        is_group: s.is_group,
        link: s.link.as_ref().map(|l| l.action.clone()),
        under_pointer: local(i).is_some_and(|p| s.rect.contains(p)),
    });
    let mut under = Under {
        shapes: shapes.collect(),
        top: None,
        shown: states
            .iter()
            .zip(&placed.shapes)
            .map(|(a, s)| a.visible && a.opacity > 0.0 && !look.hidden.contains(&s.id))
            .collect(),
        pick: Pick::Nothing,
    };
    let shows = |id| under.shows(id);
    let top = show.top(doc, timeline, &under.shapes, &shows);
    // El enlace de un texto vale si su objeto es el de arriba, o uno de dentro de él.
    let within = |i: usize| {
        let mut at = top;
        while let Some(k) = at.filter(|k| *k != i) {
            at = under.shapes[k].parent;
        }
        at.is_some()
    };
    let text = placed.links.iter().rev().find(|l| {
        match placed.shapes.iter().position(|s| s.id == l.shape) {
            Some(i) => l.text && within(i) && local(i).is_some_and(|p| l.rect.contains(p)),
            // Los del patrón y el diseño quedan debajo de todo.
            None => top.is_none() && l.rect.contains(at),
        }
    });
    under.pick = match text {
        Some(l) => Pick::Link(l.link.clone()),
        None => {
            let clip = |id: ShapeId| look.playable.contains(&id).then_some(Pick::Clip(id));
            match show.target(doc, timeline, &under.shapes, &shows) {
                Some(target) if starts(doc, timeline, target.shape, look) => Pick::Shape,
                Some(target) if target.link == Some(Action::PlayMedia) => {
                    clip(target.shape).unwrap_or(Pick::Nothing)
                }
                Some(target) => placed
                    .shapes
                    .iter()
                    .find(|s| s.id == target.shape)
                    .and_then(|s| s.link.clone())
                    .map_or(Pick::Nothing, Pick::Link),
                None => top
                    .and_then(|i| clip(under.shapes[i].id))
                    .unwrap_or(Pick::Nothing),
            }
        }
    };
    under.top = top;
    under
}

/// ¿Avanza un clic donde no hay nada que haga algo? Una diapositiva puede tenerlo desactivado:
/// entonces solo quedan sus animaciones, y se pasa a otra con el teclado, la rueda, un enlace o
/// los botones del orador.
pub fn click_advances(doc: &Presentation, show: &ShowState) -> bool {
    let transition = doc
        .slides
        .get(show.slide)
        .and_then(|s| s.transition.as_ref());
    transition.is_none_or(|t| t.advance_on_click)
        || show.playing
        || show.step < ShowState::steps(doc, show.slide)
}

/// ¿Empieza algo al pulsar `shape`? Un vídeo o un sonido que no se puede reproducir no cuenta, y un
/// clic en él avanza.
fn starts(doc: &Presentation, timeline: &Timeline, shape: ShapeId, look: &Look) -> bool {
    !doc.show.without_animation
        && timeline.effects().iter().any(|e| {
            e.sequence == Sequence::Trigger(shape)
                && (e.class != AnimClass::Media || look.playable.contains(&e.shape))
        })
}

fn unmove(p: Point, center: Point, a: &AnimState) -> Option<Point> {
    if a.scale_x.abs() <= f64::EPSILON || a.scale_y.abs() <= f64::EPSILON {
        return None;
    }
    let (x, y) = (p.x - center.x - a.offset_x, p.y - center.y - a.offset_y);
    let (sin, cos) = (-a.rotate.to_radians()).sin_cos();
    Some(Point::new(
        center.x + (x * cos - y * sin) / a.scale_x,
        center.y + (x * sin + y * cos) / a.scale_y,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use deckcraft_anim::{Click, ShowAction};
    use deckcraft_engine::{Session, render::place_slide};
    use serde_json::json;

    #[test]
    fn a_shape_starts_its_animation_and_the_rest_advances() {
        let mut s = Session::with_new();
        let mut shape = |x: u32| {
            let rect = json!({"preset": "rect", "rect": [x, 400, 50, 50]});
            s.execute("shape.insert", &rect).unwrap()["id"]
                .as_u64()
                .unwrap()
        };
        let (button, hidden) = (shape(100), shape(300));
        for (command, params) in [
            ("animation.add", json!({"effect": "fade", "ids": [hidden]})),
            ("animation.timing", json!({"index": 0, "trigger": button})),
        ] {
            s.execute(command, &params).unwrap();
        }
        let doc = s.active().unwrap().doc.clone();
        let (placed, timeline) = (place_slide(&doc, 0), ShowState::timeline(&doc, 0));
        let mut show = ShowState::new(&doc);
        let hidden = ShapeId(hidden as u32);
        let shown = |show: &ShowState| {
            let state = Triggers::of(show).state(&timeline, (hidden, None), (show.step, 0.0));
            state.visible
        };
        let look = |show: &ShowState, x: f64| {
            under(
                &doc,
                &placed,
                &timeline,
                show,
                0.0,
                Point::new(x, 425.0),
                &Look::default(),
            )
        };
        assert!(!shown(&show));
        // Lo que aún no se ve no se puede pulsar.
        assert!(matches!(look(&show, 325.0).pick, Pick::Nothing));
        let on = look(&show, 125.0);
        assert!(matches!(on.pick, Pick::Shape));
        let click = show.click(&doc, &timeline, &on.shapes, &|id| on.shows(id), 1.0, None);
        assert_eq!(click, Click::Animated);
        assert!(show.trigger_playing());
        show.tick(&timeline, 3.0);
        assert!(shown(&show) && !show.trigger_playing());
        // En el fondo se avanza: no hay más diapositivas.
        let off = look(&show, 600.0);
        let click = show.click(&doc, &timeline, &off.shapes, &|id| off.shows(id), 4.0, None);
        assert_eq!(click, Click::Show(ShowAction::End));
    }

    #[test]
    fn a_slide_can_ignore_clicks_once_its_animations_are_over() {
        let mut s = Session::with_new();
        let shape = json!({"preset": "rect", "rect": [100, 400, 50, 50]});
        let id = s.execute("shape.insert", &shape).unwrap()["id"].clone();
        s.execute("animation.add", &json!({"effect": "fade", "ids": [id]}))
            .unwrap();
        s.execute("slide.new", &json!({})).unwrap();
        s.execute("slide.go", &json!({"index": 0})).unwrap();
        let doc = s.active().unwrap().doc.clone();
        assert!(click_advances(&doc, &ShowState::new(&doc)));
        s.execute("transition.timing", &json!({"onClick": false}))
            .unwrap();
        let doc = s.active().unwrap().doc.clone();
        let mut show = ShowState::new(&doc);
        assert!(click_advances(&doc, &show));
        show.next(&doc);
        assert!(show.playing && click_advances(&doc, &show));
        show.next(&doc);
        assert!(!click_advances(&doc, &show));
        // El teclado y los botones sí pasan a la siguiente.
        assert_eq!(show.next(&doc), ShowAction::Slide(1));
        assert!(click_advances(&doc, &show));
    }
}

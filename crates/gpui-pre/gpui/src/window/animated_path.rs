use super::*;

slotmap::new_key_type! {
    pub(crate) struct AnimatedPathId;
}

pub(super) struct AnimatedPath {
    update: Box<dyn FnMut(&Window, &App) -> Option<Path<Pixels>>>,
    color: Background,
    mask: ContentMask<Pixels>,
    scale: f32,
    due: bool,
}

// OxideTerm: bounded path motion can reuse the scene without invalidating UI layout.
impl Window {
    /// Paints a path whose geometry can advance on VSync without rendering the view again.
    ///
    /// The current content mask reserves the path's drawing order and clips every update.
    /// This ends shared ordering in enclosing paint layers. A clipped frame keeps
    /// its reservation while the mask is nonempty. A repaint supplies the initial
    /// geometry instead of also stepping the superseded callback.
    /// Color, opacity and transforms remain fixed until the owning view paints again.
    /// Return `None` to erase the path and stop requesting frames. Callers must also end
    /// decorative motion on reduced motion, lost visibility or focus as appropriate.
    /// The window owns the callback; a draw that omits the path releases it, including
    /// when a cached view stops replaying it. No independent task or timer is created.
    pub fn paint_animated_path(
        &mut self,
        mut path: Path<Pixels>,
        color: impl Into<Background>,
        update: impl FnMut(&Window, &App) -> Option<Path<Pixels>> + 'static,
    ) {
        self.invalidator.debug_assert_paint();
        let color = color.into().opacity(self.element_opacity());
        let mask = self.content_mask();
        let scale = self.scale_factor();
        path.color = color;
        path.content_mask = mask;
        let id = self.animated_paths.insert(AnimatedPath {
            update: Box::new(update),
            color,
            mask,
            scale,
            due: false,
        });
        if self
            .next_frame
            .scene
            .insert_animated_path(id, path.scale(scale))
        {
            self.schedule_path_animation_frame();
        } else {
            self.animated_paths.remove(id);
        }
    }

    fn schedule_path_animation_frame(&mut self) {
        if !self.path_animation_frame_pending && !self.animated_paths.is_empty() {
            self.path_animation_frame_pending = true;
            self.on_next_frame(|window, _| {
                // Other callbacks can still invalidate views. Defer stepping until
                // we know which owners repainted and which replayed cached paint.
                window.path_animation_frame_pending = false;
                for animation in window.animated_paths.values_mut() {
                    animation.due = true;
                    window.needs_present.set(true);
                }
            });
        }
    }

    pub(super) fn advance_animated_paths(&mut self, cx: &App) {
        if self.animated_paths.is_empty() {
            return;
        }
        let mut animations = mem::take(&mut self.animated_paths);
        for index in 0..self.rendered_frame.scene.animated_paths.len() {
            let id = self.rendered_frame.scene.animated_paths[index].animation;
            let Some(animation) = animations.get_mut(id) else {
                continue;
            };
            if !mem::take(&mut animation.due) {
                continue;
            }
            let path = (animation.update)(self, cx).map(|mut path| {
                path.color = animation.color;
                path.content_mask = animation.mask;
                path.scale(animation.scale)
            });
            let finished = path.is_none();
            self.rendered_frame.scene.update_animated_path(index, path);
            self.needs_present.set(true);
            if finished {
                animations.remove(id);
            }
        }
        self.animated_paths = animations;
        self.schedule_path_animation_frame();
    }
}

#[cfg(test)]
mod tests;

use super::*;
pub(super) fn show(
    ui: &mut Ui,
    s: &mut Studio,
    c: &Clip,
    v: &mut Controls,
    id: edit::ClipId,
    sample: &Arc<crate::files::Sample>,
) {
    let k = s.project.clock();
    let duration = k.span(c.start.into(), c.end().into()) as f32;
    let data = crate::dsp::stretch::ready(sample, c, &k);
    let rendering = data.is_none();
    let recording = crate::audio::Recording::prepared(
        data.unwrap_or_else(|| crate::dsp::stretch::Prepared {
            sample: sample.clone(),
            offset: c.offset.into(),
            reversed: false,
            looped: None,
        }),
        c,
    );
    if let Some(wheel) = zoom::wheel(ui, ui.available_rect_before_wrap()) {
        let next = (v.zoom * wheel.x).clamp(1., ZOOM_MAX);
        v.offset = zoom::under(v.offset, wheel.at.x, next / v.zoom);
        v.zoom = next;
    }
    let width = ui.available_width() * v.zoom;
    let height = (ui.available_height() - 65.).clamp(80., 330.);
    let head = f64::from(s.cursor_beat() - c.start);
    let head = (0.0..f64::from(c.length))
        .contains(&head)
        .then(|| 7. + (width - 14.) * head as f32 / c.length);
    let id_follow = ui.id().with(("follow", c.id.0));
    if let Some(to) = s.follow(ui, id_follow, v.offset, ui.available_width(), width, head) {
        v.offset = to;
    }
    let boost = sample.boost();
    let view = ScrollArea::horizontal()
        .horizontal_scroll_offset(v.offset)
        .id_salt(("wave-scroll", c.id.0))
        .show(ui, |ui| {
            let (r, hit) = ui.allocate_exact_size(vec2(width, height), Sense::click());
            let p = ui.painter_at(r);
            p.rect_filled(r, 4., BASE);
            let area = r.shrink2(vec2(7., if height < 100. { 16. } else { 21. }));
            let scale = area.width() / c.length;
            let x = |b: f32| area.left() + scale * b;
            let beat = |pos: Pos2| ((pos.x - area.left()) / scale).clamp(0., c.length);
            let time = |b: f32| k.span(c.start.into(), (c.start + b).into());
            let m = &s.project.meter;
            timeline_grid(
                &p,
                m,
                Rect::from_min_max(pos2(x(-c.start), area.top()), area.max),
                scale,
                r.top() + 10.,
            );
            let visible = area.intersect(p.clip_rect());
            for pixel in visible.left().ceil() as i32..visible.right().ceil() as i32 {
                let xx = pixel as f32;
                let b = (xx - area.left()) / scale;
                let peak = recording.peak(time(b), time(b + 1. / scale), duration.into());
                let amp = (peak * boost).min(1.) * area.height() * 0.47;
                p.vline(
                    xx,
                    area.center().y - amp..=area.center().y + amp,
                    Stroke::new(1_f32, MINT),
                );
            }
            if let Some(d) = v.analysis.get() {
                for (list, h, col) in [(&d.hits, 9., AMBER), (&d.beats, 17., FG)] {
                    for &second in list {
                        let src = if c.reverse {
                            sample.seconds() - second
                        } else {
                            second
                        };
                        let xx = x(edit::clips::beat(&k, c, src) - c.start);
                        if visible.x_range().contains(xx) {
                            p.vline(
                                xx,
                                area.bottom() - h..=area.bottom(),
                                Stroke::new(1_f32, col),
                            );
                        }
                    }
                }
            }
            if rendering {
                text(
                    &p,
                    visible.left_top() + vec2(8., 8.),
                    Align2::LEFT_TOP,
                    "Rendering…",
                    12.,
                    DIM,
                );
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(60));
            }
            let handle = |key: usize, xx: f32, y: f32, color: Color32, hint: &str| {
                let rect = Rect::from_center_size(pos2(xx, y), vec2(11., 12.));
                p.rect_filled(rect.shrink(1.), 2., color);
                ui.interact(rect, hit.id.with(key), Sense::click_and_drag())
                    .on_hover_cursor(CursorIcon::ResizeHorizontal)
                    .on_hover_text(hint)
            };
            if hit.double_clicked()
                && let Some(pos) = hit.interact_pointer_pos()
            {
                let b = beat(pos);
                let source = edit::clips::source(&k, c, c.start + b);
                s.arrange_edit(|p| {
                    edit::warp_marker(p, id, None, Some(WarpMarker { beat: b, source }))
                });
            }
            for (i, &point) in c.time.markers.iter().enumerate() {
                let xx = x(point.beat);
                p.vline(xx, area.y_range(), Stroke::new(1_f32, AMBER));
                let h = handle(
                    100 + i,
                    xx,
                    area.center().y,
                    AMBER,
                    "Drag warp marker · Right-click to remove",
                );
                if h.secondary_clicked() {
                    s.arrange_edit(|p| edit::warp_marker(p, id, Some(i), None));
                } else if h.dragged()
                    && let Some(pos) = h.interact_pointer_pos()
                {
                    s.arrange_edit(|p| {
                        edit::warp_marker(
                            p,
                            id,
                            Some(i),
                            Some(WarpMarker {
                                beat: beat(pos),
                                ..point
                            }),
                        )
                    });
                }
            }
            for (i, head, secs) in [(0, true, c.fade_in), (1, false, c.fade_out)] {
                let seconds = if head { secs } else { duration - secs };
                let xx = x(k.beat(k.seconds(c.start.into()) + seconds as f64) as f32 - c.start);
                let edge = if head { area.left() } else { area.right() };
                line(&p, pos2(edge, area.bottom()), pos2(xx, area.top()), FG);
                let h = handle(i, xx, area.top(), FG, "Drag fade");
                if h.dragged()
                    && let Some(pos) = h.interact_pointer_pos()
                {
                    let t = time(beat(pos)) as f32;
                    s.arrange_edit(|p| {
                        edit::set_fades(
                            p,
                            &[id],
                            false,
                            if head { t } else { c.fade_in },
                            if head { c.fade_out } else { duration - t },
                        )
                    });
                }
                let h = handle(i + 2, edge, area.bottom(), ACCENT, "Trim edge");
                if h.drag_stopped()
                    && let Some(pos) = h.interact_pointer_pos()
                {
                    let delta = (pos.x - edge) / scale;
                    let ids: Vec<_> = s.clip_ids(id.0, id.1).into_iter().collect();
                    s.arrange_edit(|p| edit::resize_clips(p, &ids, true, head, delta));
                }
            }
            if let Some(l) = c.loop_region {
                let xx = |src| {
                    x(edit::clips::beat(&k, c, src) - c.start).clamp(area.left(), area.right())
                };
                let y = r.bottom() - 6.;
                line(&p, pos2(xx(l.start), y), pos2(xx(l.end), y), MINT);
                for (i, src) in [(4, l.start), (5, l.end)] {
                    let h = handle(i, xx(src), y, MINT, "Loop boundary");
                    if h.dragged()
                        && let Some(pos) = h.interact_pointer_pos()
                    {
                        let mut region = l;
                        let src = edit::clips::source(&k, c, c.start + beat(pos));
                        if i == 4 {
                            region.start = src
                        } else {
                            region.end = src
                        }
                        s.arrange_edit(|p| edit::set_loop_region(p, &[id], false, Some(region)));
                    }
                }
            } else {
                text(
                    &p,
                    pos2(visible.left() + 5., r.bottom() - 10.),
                    Align2::LEFT_CENTER,
                    "Double-click to add a warp marker",
                    11.,
                    DIM,
                );
            }
        });
    v.offset = view.state.offset.x;
}

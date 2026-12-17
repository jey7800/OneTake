use super::*;
impl Editor {
    pub(super) fn timeline(&mut self, ui: &mut Ui, doc: &mut Document, dirty: &mut bool) {
        let total = self.seq.duration();
        if total == 0 {
            return;
        }
        let mark = Color32::from_rgb(255, 117, 108);
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(mark, format!("{} mistakes", self.marks.len()));
            if ui.button("Previous").clicked()
                && let Some(&t) = self.marks.iter().rev().find(|&&t| t < self.at)
            {
                self.seek(t)
            }
            if ui.button("Next").clicked()
                && let Some(&t) = self.marks.iter().find(|&&t| t > self.at)
            {
                self.seek(t)
            }
            ui.separator();
            ui.colored_label(GOLD, format!("{} silences", self.gaps.len()));
            if ui.button("Find silence").clicked()
                && let Some(&(t, _)) = self
                    .gaps
                    .iter()
                    .find(|&&(t, _)| t > self.at)
                    .or(self.gaps.first())
            {
                self.seek(t)
            }
            ui.add(
                Slider::new(&mut self.zoom, 1.0..=128.)
                    .logarithmic(true)
                    .suffix("×"),
            );
        });
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 106.), Sense::click_and_drag());
        let span = ((total as f64 / self.zoom as f64) as u64).max(1);
        let anchor = ui.id().with("timeline-anchor");
        let mut left = self.at.saturating_sub(span / 2).min(total - span);
        if response.dragged() || response.drag_stopped() {
            left = ui
                .data(|d| d.get_temp::<u64>(anchor))
                .unwrap_or(left)
                .min(total - span)
        } else {
            ui.data_mut(|d| d.insert_temp(anchor, left));
        }
        let right = left + span;
        let x = |t: u64| r.left() + r.width() * ((t as f64 - left as f64) / span as f64) as f32;
        let time = |px: f32| {
            left + (((px - r.left()) / r.width()).clamp(0., 1.) as f64 * span as f64) as u64
        };
        let p = ui.painter_at(r);
        let top = r.top();
        let mid = top + 60.;
        p.rect_filled(r, 5, Color32::from_rgb(17, 26, 37));
        let steps = (r.width() / 145.).floor().max(1.) as u64;
        for i in 0..steps {
            let t = left + span * i / steps;
            let tick = x(t);
            p.vline(tick + 1., top + 5. ..=top + 15., Stroke::new(1., MUTED));
            p.text(
                pos2(tick + 6., top + 9.),
                Align2::LEFT_CENTER,
                stamp(t),
                FontId::monospace(10.),
                MUTED,
            );
        }
        let mut start = 0;
        let selected = self.selected();
        for (i, c) in self.seq.0.iter().enumerate() {
            let end = start + c.duration();
            if start < right && end > left {
                let l = x(start.max(left));
                let h = x(end.min(right));
                let block = Rect::from_min_max(pos2(l, top + 18.), pos2(h, r.bottom() - 1.));
                let active = selected == Some(i);
                p.rect_filled(
                    block,
                    4,
                    if active {
                        Color32::from_rgb(23, 83, 83)
                    } else {
                        Color32::from_rgb(34, 50, 68)
                    },
                );
                if let Some(peaks) = self.peaks.get(&c.source_id) {
                    let mut px = l;
                    while px < h {
                        let idx = |px| {
                            ((c.source_in + time(px).clamp(start, end) - start) / wave::STEP)
                                as usize
                        };
                        let a = idx(px);
                        let b = idx((px + 2.).min(h)).max(a + 1).min(peaks.len());
                        if let Some(values) = peaks.get(a..b) {
                            let peak = *values.iter().max().unwrap_or(&0) as f32;
                            let dy = (peak / 32768.).sqrt() * 30. + 1.;
                            p.vline(
                                px,
                                mid - dy..=mid + dy,
                                Stroke::new(1.5, if active { MINT } else { MUTED }),
                            );
                        }
                        px += 2.;
                    }
                }
                if h - l > 50. {
                    p.text(
                        block.left_top() + vec2(6., 3.),
                        Align2::LEFT_TOP,
                        format!("#{}", i + 1),
                        FontId::monospace(11.),
                        Color32::WHITE,
                    );
                }
                p.vline(l, top + 18. ..=r.bottom(), Stroke::new(2., Color32::BLACK));
            }
            start = end;
        }
        for &(a, b) in &self.gaps {
            if b <= left || a >= right {
                continue;
            }
            let gap = Rect::from_min_max(
                pos2(x(a.max(left)), top + 20.),
                pos2(x(b.min(right)), r.bottom()),
            );
            p.rect_filled(gap, 2, Color32::from_rgba_unmultiplied(255, 188, 72, 65));
            p.hline(gap.x_range(), r.bottom() - 2., Stroke::new(3., GOLD));
        }
        for &t in &self.marks {
            if !(left..=right).contains(&t) {
                continue;
            }
            p.vline(x(t), top + 9. ..=r.bottom(), Stroke::new(1.5, mark));
            p.circle_filled(pos2(x(t), top + 9.), 4., mark);
        }
        p.vline(
            x(self.at),
            top..=r.bottom(),
            Stroke::new(2., Color32::WHITE),
        );
        if let Some(pt) = response.interact_pointer_pos()
            && (response.clicked() || response.dragged())
        {
            let mut t = time(pt.x);
            if pt.y < top + 18.
                && let Some(&m) = self.marks.iter().min_by_key(|m| m.abs_diff(t))
                && (pt.x - x(m)).abs() < 7.
            {
                t = m
            }
            self.seek(t);
        }
        if let Some(pt) = response.hover_pos() {
            p.vline(pt.x, top..=r.bottom(), Stroke::new(1., MUTED));
            response.on_hover_text(stamp(time(pt.x)));
        }
        ui.horizontal_wrapped(|ui| {
            if self.scan.is_some() {
                ui.label("Reading audio…");
            }
            if let Some(&(a, b)) = self
                .gaps
                .iter()
                .find(|&&(a, b)| a <= self.at && self.at < b)
            {
                ui.colored_label(GOLD, format!("Silence   {} – {}", stamp(a), stamp(b)));
                if ui.button("Remove this silence").clicked() {
                    let mut next = self.seq.clone();
                    next.cut(a, b);
                    self.apply(doc, dirty, next, a, 0);
                }
            } else {
                ui.colored_label(
                    MUTED,
                    "Click to seek   ·   Drag to scrub   ·   Arrow keys step one frame",
                );
            }
        });
    }
}

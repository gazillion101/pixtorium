//! UX-131: the number box beside a slider is egui's own part of the
//! slider, with no name of its own; a screen reader read it as a bare
//! "spin button 30". After each frame it is named after the slider it
//! belongs to: "Exposure value" (a name of its own, so a control is still
//! found by its slider's name alone).

use eframe::egui;
use egui::accesskit::{NodeId, Role};

/// The egui plugin that names the sliders' number boxes.
pub struct NumberNames;

impl egui::Plugin for NumberNames {
    fn debug_name(&self) -> &'static str {
        "ui::NumberNames"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        let Some(update) = output.platform_output.accesskit_update.as_mut() else {
            return;
        };
        name_number_boxes(&mut update.nodes);
    }
}

/// Names each unnamed spin button after the slider just before it among
/// its siblings ("… value").
pub fn name_number_boxes(nodes: &mut [(NodeId, egui::accesskit::Node)]) {
    use std::collections::HashMap;
    let at: HashMap<NodeId, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i))
        .collect();
    let mut names: Vec<(usize, String)> = Vec::new();
    for (_, node) in nodes.iter() {
        let mut slider: Option<String> = None;
        for child in node.children() {
            let Some(&i) = at.get(child) else {
                continue;
            };
            let c = &nodes[i].1;
            match c.role() {
                // Named by its own label, or by the label it points to.
                Role::Slider => {
                    slider = c.label().map(str::to_string).or_else(|| {
                        c.labelled_by().iter().find_map(|id| {
                            let l = &nodes[*at.get(id)?].1;
                            l.label().or(l.value()).map(str::to_string)
                        })
                    })
                }
                Role::SpinButton if c.label().is_none_or(|l| l.trim().is_empty()) => {
                    if let Some(name) = slider.take() {
                        // After the Arabic is read back (LC-20): this name is too.
                        let named = crate::i18n::tr_args("{name} value", &[("name", &name)]);
                        names.push((i, crate::arabic::written_as(&named)));
                    }
                }
                _ => slider = None,
            }
        }
    }
    for (i, name) in names {
        nodes[i].1.set_label(name);
    }
}

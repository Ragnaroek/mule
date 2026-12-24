use egui::{Frame, Margin, Vec2};
use mule_elf::{ElfBinary, SectionFlag, SectionType, SegmentType};

use crate::view::{self, BinaryViewWidget, TileWidget};

const SIDE_SEG_MARGIN: i8 = 8;

// labels should use the same character count, so that the monospace labels keep the same width
const BAR_LABEL_FILE: &'static str = "file";
const BAR_LABEL_MEM: &'static str = "mem ";

/// pre-computed data, to avoid doing this on each render
struct ElfBinaryInfoCache {
    total_mem_size: u64,
    /// virtual base addr for the memory image (the lowest starting address found
    /// in the memory loaded sections)
    mem_base: u64,
}

pub struct ElfViewWidget {
    binary: ElfBinary,
    info_cache: ElfBinaryInfoCache,

    tile_header: TileWidget,
    tiles_program_headers: Vec<TileWidget>,
    tiles_section_headers: Vec<TileWidget>,

    selected: ElfSelected,
}

#[derive(PartialEq)]
enum ElfSelected {
    Header,
    ProgramHeader(usize),
    SectionHeader(usize),
}

impl ElfBinaryInfoCache {
    pub fn new(binary: &ElfBinary) -> ElfBinaryInfoCache {
        let mut mem_base = u64::MAX;
        let mut mem_end = 0u64;

        for ph in &binary.program_header_table {
            if ph.p_type == SegmentType::Load && ph.mem_size > 0 {
                mem_base = mem_base.min(ph.virtual_address);
                mem_end = mem_end.max(ph.virtual_address.saturating_add(ph.mem_size));
            }
        }

        let total_mem_size = if mem_end > mem_base {
            mem_end - mem_base
        } else {
            0
        };

        ElfBinaryInfoCache {
            mem_base,
            total_mem_size,
        }
    }
}

impl ElfViewWidget {
    pub fn new(binary: ElfBinary) -> ElfViewWidget {
        let mut tiles_program_headers = Vec::with_capacity(binary.program_header_table.len());
        for (i, prog_header) in binary.program_header_table.iter().enumerate() {
            tiles_program_headers.push(TileWidget::new(
                format!("ph{}", i),
                format!("Program Header @0x{:x}", prog_header.virtual_address),
            ));
        }

        let mut tiles_section_headers = Vec::with_capacity(binary.section_header_table.len());
        for (i, sec_header) in binary.section_header_table.iter().enumerate() {
            let title_name = if sec_header.name.is_empty() {
                &format!("{:?}", sec_header.s_type)
            } else {
                &sec_header.name
            };

            tiles_section_headers.push(TileWidget::new(
                format!("sh{}", i),
                format!("Section Header {}", title_name),
            ));
        }

        let info_cache = ElfBinaryInfoCache::new(&binary);

        ElfViewWidget {
            binary,
            info_cache,

            tile_header: TileWidget::new("h".to_string(), "Header".to_string()),
            tiles_program_headers,
            tiles_section_headers,

            selected: ElfSelected::Header,
        }
    }
}

impl BinaryViewWidget for ElfViewWidget {
    fn show(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("master_panel")
            .resizable(true)
            .default_size(300.0)
            .frame(Frame::new().inner_margin(Margin::same(SIDE_SEG_MARGIN)))
            .show(ui, |ui| {
                bar_legend(ui);
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self
                        .tile_header
                        .show(ui, |ui| {
                            ui.label(&format!(
                                "Program headers: {}",
                                self.binary.program_header_table.len()
                            ));
                            ui.label(&format!(
                                "Sections: {}",
                                self.binary.section_header_table.len()
                            ));

                            let track_size = track_size(ui);
                            view::size_bar(
                                ui,
                                BAR_LABEL_FILE,
                                Some((0, self.binary.size as u64)),
                                self.binary.size as u64,
                                view::BAR_FILE_COLOR,
                                track_size,
                            );
                            view::size_bar(
                                ui,
                                BAR_LABEL_MEM,
                                Some((0, self.info_cache.total_mem_size)), // TODO collect all mem segments and then render them for the header
                                self.info_cache.total_mem_size,
                                view::BAR_MEM_COLOR,
                                track_size,
                            );
                        })
                        .clicked()
                    {
                        self.selected = ElfSelected::Header;
                    }
                    self.tile_header
                        .set_selected(self.selected == ElfSelected::Header);
                    ui.add_space(SIDE_SEG_MARGIN as f32);

                    for i in 0..self.binary.program_header_table.len() {
                        let prog_header_tile = &mut self.tiles_program_headers[i];
                        let prog_header = &self.binary.program_header_table[i];
                        if prog_header_tile
                            .show(ui, |ui| {
                                ui.label(&format!("type: {}", prog_header.p_type));

                                let track_size = track_size(ui);
                                view::size_bar(
                                    ui,
                                    BAR_LABEL_FILE,
                                    Some((prog_header.offset, prog_header.file_size)),
                                    self.binary.size as u64,
                                    view::BAR_FILE_COLOR,
                                    track_size,
                                );

                                let mem_span = if prog_header.p_type == SegmentType::Load
                                    && prog_header.mem_size != 0
                                {
                                    Some((
                                        prog_header.virtual_address - self.info_cache.mem_base,
                                        prog_header.mem_size,
                                    ))
                                } else {
                                    None
                                };
                                view::size_bar(
                                    ui,
                                    BAR_LABEL_MEM,
                                    mem_span,
                                    self.info_cache.total_mem_size as u64,
                                    view::BAR_MEM_COLOR,
                                    track_size,
                                );
                            })
                            .clicked()
                        {
                            self.selected = ElfSelected::ProgramHeader(i);
                        }
                        prog_header_tile
                            .set_selected(self.selected == ElfSelected::ProgramHeader(i));
                        ui.add_space(SIDE_SEG_MARGIN as f32);
                    }

                    for i in 0..self.binary.section_header_table.len() {
                        let sec_header_tile = &mut self.tiles_section_headers[i];
                        let sec_header = &self.binary.section_header_table[i];
                        if sec_header_tile
                            .show(ui, |ui| {
                                ui.label(&format!("type: {}", sec_header.s_type));

                                let track_size = track_size(ui);

                                let file_size = if sec_header.s_type == SectionType::NoBits {
                                    0
                                } else {
                                    sec_header.size
                                };
                                view::size_bar(
                                    ui,
                                    BAR_LABEL_FILE,
                                    Some((sec_header.offset, file_size)),
                                    self.binary.size as u64,
                                    view::BAR_FILE_COLOR,
                                    track_size,
                                );

                                let mem_span = if sec_header.flags.contains(&SectionFlag::Alloc)
                                    && sec_header.size > 0
                                {
                                    Some((
                                        sec_header.virtual_address - self.info_cache.mem_base,
                                        sec_header.size,
                                    ))
                                } else {
                                    None
                                };

                                view::size_bar(
                                    ui,
                                    BAR_LABEL_MEM,
                                    mem_span,
                                    self.info_cache.total_mem_size as u64,
                                    view::BAR_MEM_COLOR,
                                    track_size,
                                );
                            })
                            .clicked()
                        {
                            self.selected = ElfSelected::SectionHeader(i);
                        }
                        sec_header_tile
                            .set_selected(self.selected == ElfSelected::SectionHeader(i));
                        ui.add_space(SIDE_SEG_MARGIN as f32);
                    }
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {});
    }
}

fn track_size(ui: &egui::Ui) -> Vec2 {
    let font = egui::FontId::monospace(view::BAR_FONT_SIZE);
    // widest label; monospace, so "file" and "mem " are the same width
    let label_w = ui
        .painter()
        .layout_no_wrap(BAR_LABEL_FILE.into(), font, egui::Color32::WHITE)
        .size()
        .x;
    let spacing = ui.spacing().item_spacing.x;
    let w = ui.available_width() - label_w - view::BAR_VALUE_WIDTH - 2.0 * spacing;
    Vec2::new(w.max(20.0), view::BAR_TRACK_HEIGHT)
}

fn legend_item(ui: &mut egui::Ui, color: egui::Color32, label: &str, hint: &str) {
    ui.spacing_mut().item_spacing.x = 5.0; // swatch to label
    let (rect, swatch) = ui.allocate_exact_size(Vec2::new(10.0, 8.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 2.0, color);
    let text = ui.label(
        egui::RichText::new(label)
            .font(egui::FontId::monospace(view::BAR_FONT_SIZE))
            .color(view::BAR_DIM_TEXT),
    );
    swatch.union(text).on_hover_text(hint);
}

fn bar_legend(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        legend_item(
            ui,
            view::BAR_FILE_COLOR,
            "file",
            "Position and size in the ELF file",
        );
        ui.add_space(10.0);
        legend_item(
            ui,
            view::BAR_MEM_COLOR,
            "memory",
            "Position and size in memory (vaddr)",
        );
        ui.add_space(10.0);
        legend_item(
            ui,
            view::BAR_OFFCUT_COLOR,
            "offcut",
            "Allocated by p_align, but not used",
        );
    });
}

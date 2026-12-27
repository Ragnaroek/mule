use egui::{Frame, Margin, Vec2};
use mule_elf::{ElfBinary, ProgramHeader, SectionFlag, SectionType, SegmentType};

use crate::view::{self, BinaryViewWidget, TileWidget};

const SIDE_SEG_MARGIN: i8 = 8;

// labels should use the same character count, so that the monospace labels keep the same width
const BAR_LABEL_FILE: &'static str = "file";
const BAR_LABEL_MEM: &'static str = "mem ";

/// Pre-computed data, to avoid doing this on each render
struct ElfBinaryInfoCache {
    /// virtual base addr for the memory image (the lowest starting address found
    /// in the memory loaded sections)
    base: u64,
    len: u64,

    /// summary of prog_headers and sec_headers info.
    /// copied to it's own SegementInfo so it doesn't have to
    /// be combined in the render loop.
    summary: SegmentInfo,
    /// Always the same size as ProgramHeaders in the binary.
    /// Index in Vec corresponds the same index in the program_header_table Vec
    /// of the parsed elf binary.
    prog_headers: Vec<SegmentInfo>,
    sec_headers: Vec<SegmentInfo>,

    /// child elements of a PT_LOAD Program Header. Can either be
    /// a section or another Program header. This info describes
    /// what section/program header is loaded along with the the PT_LOAD.
    /// The Vec has program_header.len() size and the index of the program header
    /// is the same in the child vec. None PT_LOAD program headers always have
    /// a None entry.
    pt_load_childs: Vec<Vec<PtLoadChild>>,
}

#[derive(Clone)]
enum PtLoadChild {
    ProgramHeader(usize),
    Section(usize),
}

// Pre-computed segment info for file and memory segments
struct SegmentInfo {
    file: (u64, u64),
    mem: MemorySegment,
}

#[derive(Debug)]
struct MemorySegment {
    /// netto used memory ranges by the program. (offset, len)
    used: Vec<(u64, u64)>,

    /// brutto total memory allocated, including page boundaries.
    /// (offset, len)
    allocated: Option<(u64, u64)>,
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
    pub fn build(binary: &ElfBinary) -> ElfBinaryInfoCache {
        let mut alloc_mem_base = u64::MAX;
        let mut alloc_mem_end = 0u64;

        // compute the mem_base and mem_end first
        for ph in &binary.program_header_table {
            if ph.p_type == SegmentType::Load && ph.mem_size > 0 {
                let used = (
                    ph.virtual_address,
                    ph.virtual_address.saturating_add(ph.mem_size) - ph.virtual_address,
                );
                let alloc = alloc_range(ph, used);
                alloc_mem_base = alloc_mem_base.min(alloc.0);
                alloc_mem_end = alloc_mem_end.max(alloc.0 + alloc.1);
            }
        }

        let mut prog_headers = Vec::with_capacity(binary.program_header_table.len());
        let mut sec_headers = Vec::with_capacity(binary.section_header_table.len());
        let mut used_summary = Vec::new();

        for ph in &binary.program_header_table {
            let (used, allocated) = if ph.p_type == SegmentType::Load && ph.mem_size > 0 {
                let used_vaddr = (
                    ph.virtual_address,
                    ph.virtual_address.saturating_add(ph.mem_size) - ph.virtual_address,
                );

                let alloc = alloc_range(ph, used_vaddr);
                let used = (used_vaddr.0 - alloc_mem_base, used_vaddr.1);
                used_summary.push(used);
                (vec![used], Some((alloc.0 - alloc_mem_base, alloc.1)))
            } else {
                (vec![], None)
            };

            prog_headers.push(SegmentInfo {
                file: (ph.offset, ph.file_size),
                mem: MemorySegment { used, allocated },
            });
        }

        for sh in &binary.section_header_table {
            let file_size = if sh.s_type == SectionType::NoBits {
                0
            } else {
                sh.size
            };

            let used = if sh.flags.contains(&SectionFlag::Alloc) && sh.size > 0 {
                vec![(sh.virtual_address - alloc_mem_base, sh.size)]
            } else {
                vec![]
            };

            sec_headers.push(SegmentInfo {
                file: (sh.offset, file_size),
                mem: MemorySegment {
                    used,
                    allocated: None, // A section never allocates memory and just described memory
                },
            });
        }

        let total_mem_size = if alloc_mem_end > alloc_mem_base {
            alloc_mem_end - alloc_mem_base
        } else {
            0
        };

        let summary = SegmentInfo {
            file: (0, binary.size as u64),
            mem: MemorySegment {
                used: used_summary,
                allocated: Some((0, total_mem_size)),
            },
        };

        let pt_load_childs = build_pt_load_children();

        ElfBinaryInfoCache {
            base: alloc_mem_base,
            len: total_mem_size,
            summary,
            prog_headers,
            sec_headers,
            pt_load_childs,
        }
    }
}

fn build_pt_load_children(binary: &ElfBinary) -> Vec<Vec<PtLoadChild>> {
    let childs = vec![vec![]; binary.program_header_table.len()];

    for i in 0..binary.program_header_table.len() {
        let ph_load = &binary.program_header_table[i];
        if ph_load.p_type == SegmentType::Load {
            for ph_i in 0..binary.program_header_table.len() {
                let ph_child = &binary.program_header_table[ph_i];
                // don't treat the ph as it own child
                // && PT_LOAD can never be a child of another PT_LOAD
                // && ignore entries that have no byte to load
                if i != ph_i && ph_child.p_type != SegmentType::Load && ph_child.file_size > 0 {
                    if ph_child.offset >= ph_load.offset
                        && ph_child.offset + ph_child.file_size
                            <= ph_load.offset + ph_load.file_size
                    {

                        // child of the PT_LOAD!!!
                        // TODO Add this ph_i to the child list!!
                    }
                }
            }
        }
    }

    childs
}

fn alloc_range(ph: &ProgramHeader, used: (u64, u64)) -> (u64, u64) {
    let align = ph.align.max(1); // 0 and 1 mean "no alignment required"
    let start = (used.0 / align) * align; // round down to page/align boundary
    let may_end = (used.0 + used.1).checked_next_multiple_of(align);
    if let Some(end) = may_end {
        (start, end - start)
    } else {
        (0, 0)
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

        let info_cache = ElfBinaryInfoCache::build(&binary);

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
                                &vec![self.info_cache.summary.file],
                                None,
                                self.binary.size as u64,
                                view::BAR_FILE_COLOR,
                                track_size,
                            );
                            view::size_bar(
                                ui,
                                BAR_LABEL_MEM,
                                &self.info_cache.summary.mem.used,
                                self.info_cache.summary.mem.allocated,
                                self.info_cache.len,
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

                                let prog_header_seg_info = &self.info_cache.prog_headers[i];
                                let track_size = track_size(ui);
                                view::size_bar(
                                    ui,
                                    BAR_LABEL_FILE,
                                    &vec![prog_header_seg_info.file],
                                    None,
                                    self.binary.size as u64,
                                    view::BAR_FILE_COLOR,
                                    track_size,
                                );
                                view::size_bar(
                                    ui,
                                    BAR_LABEL_MEM,
                                    &prog_header_seg_info.mem.used,
                                    prog_header_seg_info.mem.allocated,
                                    self.info_cache.len as u64,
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

                                let sec_header_seg_info = &self.info_cache.sec_headers[i];
                                let track_size = track_size(ui);
                                view::size_bar(
                                    ui,
                                    BAR_LABEL_FILE,
                                    &vec![sec_header_seg_info.file],
                                    None,
                                    self.binary.size as u64,
                                    view::BAR_FILE_COLOR,
                                    track_size,
                                );
                                view::size_bar(
                                    ui,
                                    BAR_LABEL_MEM,
                                    &sec_header_seg_info.mem.used,
                                    None,
                                    self.info_cache.len as u64,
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

use egui::{Color32, FontId, Frame, Margin, RichText, Sense, Vec2};
use mule_elf::{ElfBinary, ProgramHeader, SectionFlag, SectionHeader, SectionType, SegmentType};

use crate::view::{self, BinaryViewWidget, TileWidget, format_size};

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
    prog_head_is_child: Vec<bool>,
    sec_head_is_child: Vec<bool>,
    /// linked to the PT_LOAD that loads the elf header.
    /// None if there is no PT_LOAD that loads the header to memory.
    elf_header_loaded_with: Option<usize>,
}

#[derive(Clone)]
enum PtLoadChild {
    ProgramHeader(usize),
    SectionHeader(usize),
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
    used_total: u64, // bytes

    /// brutto total memory allocated, including page boundaries.
    /// (offset, len)
    allocated: Option<(u64, u64)>,
}

pub struct ElfViewWidget {
    binary: ElfBinary,
    info_cache: ElfBinaryInfoCache,

    tile_header: TileWidget,
    tiles_program_headers: Vec<Option<TileWidget>>,
    tiles_section_headers: Vec<Option<TileWidget>>,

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
        let mut used_summary_total = 0;
        let mut elf_header_loaded_with = None;

        for ph_ix in 0..binary.program_header_table.len() {
            let ph = &binary.program_header_table[ph_ix];
            let (used, used_total, allocated) = if ph.p_type == SegmentType::Load && ph.mem_size > 0
            {
                let used_vaddr = (
                    ph.virtual_address,
                    ph.virtual_address.saturating_add(ph.mem_size) - ph.virtual_address,
                );

                let alloc = alloc_range(ph, used_vaddr);
                let used = (used_vaddr.0 - alloc_mem_base, used_vaddr.1);
                used_summary.push(used);
                used_summary_total += used.1;
                (
                    vec![used],
                    used.1,
                    Some((alloc.0 - alloc_mem_base, alloc.1)),
                )
            } else {
                (vec![], 0, None)
            };

            prog_headers.push(SegmentInfo {
                file: (ph.offset, ph.file_size),
                mem: MemorySegment {
                    used,
                    used_total,
                    allocated,
                },
            });

            // check whether the whole elf header is included in this PT_LOAD and loaded
            // along with it.
            if ph.p_type == SegmentType::Load
                && ph.offset == 0
                && ph.file_size >= binary.header.header_size as u64
            {
                elf_header_loaded_with = Some(ph_ix);
            }
        }

        for sh in &binary.section_header_table {
            let file_size = if sh.s_type == SectionType::NoBits {
                0
            } else {
                sh.size
            };

            let (used, used_total) = if sh.flags.contains(&SectionFlag::Alloc) && sh.size > 0 {
                (
                    vec![(sh.virtual_address - alloc_mem_base, sh.size)],
                    sh.size,
                )
            } else {
                (vec![], 0)
            };

            sec_headers.push(SegmentInfo {
                file: (sh.offset, file_size),
                mem: MemorySegment {
                    used,
                    used_total,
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
                used_total: used_summary_total,
                allocated: Some((0, total_mem_size)),
            },
        };

        let (pt_load_childs, prog_head_is_child, sec_head_is_child) =
            build_pt_load_children(binary);

        ElfBinaryInfoCache {
            base: alloc_mem_base,
            len: total_mem_size,
            summary,
            prog_headers,
            sec_headers,
            pt_load_childs,
            prog_head_is_child,
            sec_head_is_child,
            elf_header_loaded_with,
        }
    }
}

fn build_pt_load_children(binary: &ElfBinary) -> (Vec<Vec<PtLoadChild>>, Vec<bool>, Vec<bool>) {
    let mut childs = vec![vec![]; binary.program_header_table.len()];
    let mut ph_is_child = vec![false; binary.program_header_table.len()];
    let mut sh_is_child = vec![false; binary.section_header_table.len()];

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
                        childs[i].push(PtLoadChild::ProgramHeader(ph_i));
                        ph_is_child[ph_i] = true;
                    }
                }
            }

            for sh_i in 0..binary.section_header_table.len() {
                let sh_child = &binary.section_header_table[sh_i];
                if sh_child.size > 0 {
                    if sh_child.offset >= ph_load.offset
                        && sh_child.offset + sh_child.size <= ph_load.offset + ph_load.file_size
                    {
                        childs[i].push(PtLoadChild::SectionHeader(sh_i));
                        sh_is_child[sh_i] = true;
                    }
                }
            }
        }
    }

    (childs, ph_is_child, sh_is_child)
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
        let info_cache = ElfBinaryInfoCache::build(&binary);

        let mut tiles_program_headers = Vec::with_capacity(binary.program_header_table.len());
        for (i, prog_header) in binary.program_header_table.iter().enumerate() {
            if info_cache.prog_head_is_child[i] {
                tiles_program_headers.push(None);
            } else {
                tiles_program_headers.push(Some(TileWidget::new(
                    format!("ph{}", i),
                    format!("Program Header @0x{:x}", prog_header.virtual_address),
                )));
            }
        }

        let mut tiles_section_headers = Vec::with_capacity(binary.section_header_table.len());
        for (i, sec_header) in binary.section_header_table.iter().enumerate() {
            if info_cache.sec_head_is_child[i] {
                tiles_section_headers.push(None);
            } else {
                let title_name = if sec_header.name.is_empty() {
                    &format!("{:?}", sec_header.s_type)
                } else {
                    &sec_header.name
                };

                tiles_section_headers.push(Some(TileWidget::new(
                    format!("sh{}", i),
                    format!("Section Header {}", title_name),
                )));
            }
        }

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
            .size_range(200.0..=600.0)
            .frame(Frame::new().inner_margin(Margin::same(SIDE_SEG_MARGIN)))
            .show(ui, |ui| {
                bar_legend(ui);
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if self
                            .tile_header
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(&format!(
                                        "Program headers: {}",
                                        self.binary.program_header_table.len()
                                    ))
                                    .font(FontId::monospace(view::BAR_FONT_SIZE))
                                    .color(view::BAR_DIM_TEXT),
                                );

                                let total_slack = if let Some(allocated) =
                                    self.info_cache.summary.mem.allocated
                                {
                                    Some(allocated.1 - self.info_cache.summary.mem.used_total)
                                } else {
                                    None
                                };
                                slack_line(
                                    ui,
                                    format!("Sections: {}", self.binary.section_header_table.len()),
                                    total_slack,
                                );

                                let track_size = track_size(ui);
                                view::size_bar(
                                    ui,
                                    BAR_LABEL_FILE,
                                    Some(&vec![self.info_cache.summary.file]),
                                    None,
                                    self.binary.size as u64,
                                    view::BAR_FILE_COLOR,
                                    track_size,
                                );
                                view::size_bar(
                                    ui,
                                    BAR_LABEL_MEM,
                                    Some(&self.info_cache.summary.mem.used),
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

                        group_separator(ui, "Program headers");
                        for i in 0..self.binary.program_header_table.len() {
                            if self.info_cache.prog_head_is_child[i] {
                                continue;
                            }

                            let may_prog_header_tile = &mut self.tiles_program_headers[i];
                            let prog_header = &self.binary.program_header_table[i];
                            if let Some(prog_header_tile) = may_prog_header_tile {
                                if prog_header_tile
                                    .show(ui, |ui| {
                                        let prog_header_seg_info = &self.info_cache.prog_headers[i];

                                        let slack = if let Some(allocated) =
                                            prog_header_seg_info.mem.allocated
                                        {
                                            Some(allocated.1 - prog_header_seg_info.mem.used_total)
                                        } else {
                                            None
                                        };

                                        slack_line(
                                            ui,
                                            format!("type: {}", prog_header.p_type),
                                            slack,
                                        );

                                        let track_size = track_size(ui);
                                        view::size_bar(
                                            ui,
                                            BAR_LABEL_FILE,
                                            Some(&vec![prog_header_seg_info.file]),
                                            None,
                                            self.binary.size as u64,
                                            view::BAR_FILE_COLOR,
                                            track_size,
                                        );
                                        let mem: Option<&[(u64, u64)]> =
                                            if prog_header_seg_info.mem.used_total > 0 {
                                                Some(&prog_header_seg_info.mem.used)
                                            } else {
                                                None
                                            };
                                        view::size_bar(
                                            ui,
                                            BAR_LABEL_MEM,
                                            mem,
                                            prog_header_seg_info.mem.allocated,
                                            self.info_cache.len as u64,
                                            view::BAR_MEM_COLOR,
                                            track_size,
                                        );

                                        program_header_children(
                                            ui,
                                            i,
                                            &self.binary.program_header_table,
                                            &self.info_cache,
                                        );
                                        section_header_children(
                                            ui,
                                            i,
                                            &self.binary.program_header_table,
                                            &self.binary.section_header_table,
                                            &self.info_cache,
                                        );
                                        other_header_children(
                                            ui,
                                            i,
                                            &self.binary,
                                            &self.info_cache,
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
                        }

                        group_separator(ui, "Other sections");
                        for i in 0..self.binary.section_header_table.len() {
                            let may_sec_header_tile = &mut self.tiles_section_headers[i];
                            let sec_header = &self.binary.section_header_table[i];

                            if let Some(sec_header_tile) = may_sec_header_tile {
                                if sec_header_tile
                                    .show(ui, |ui| {
                                        ui.label(&format!("type: {}", sec_header.s_type));

                                        let sec_header_seg_info = &self.info_cache.sec_headers[i];
                                        let track_size = track_size(ui);
                                        view::size_bar(
                                            ui,
                                            BAR_LABEL_FILE,
                                            Some(&vec![sec_header_seg_info.file]),
                                            None,
                                            self.binary.size as u64,
                                            view::BAR_FILE_COLOR,
                                            track_size,
                                        );

                                        let mem: Option<&[(u64, u64)]> =
                                            if sec_header_seg_info.mem.used_total > 0 {
                                                Some(&sec_header_seg_info.mem.used)
                                            } else {
                                                None
                                            };
                                        view::size_bar(
                                            ui,
                                            BAR_LABEL_MEM,
                                            mem,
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
                        }
                    });
            });

        egui::CentralPanel::default().show(ui, |ui| {});
    }
}

fn program_header_children(
    ui: &mut egui::Ui,
    parent_ix: usize,
    program_headers: &[ProgramHeader],
    info_cache: &ElfBinaryInfoCache,
) {
    let mut ph_children = Vec::new();
    for child in &info_cache.pt_load_childs[parent_ix] {
        match child {
            PtLoadChild::ProgramHeader(k) => ph_children.push(k),
            _ => { /* ignore */ }
        }
    }

    if ph_children.is_empty() {
        return;
    }

    ui.separator();
    nested_heading(ui, &format!("Program headers: {}", ph_children.len()));

    let ph_parent = &program_headers[parent_ix];

    for ph_ix in ph_children {
        let ph_child = &program_headers[*ph_ix];
        let ph_child_seg_info = &info_cache.prog_headers[*ph_ix];
        nested_row(
            ui,
            12.0,
            &format!("{}", ph_child.p_type),
            size_def(ui, ph_child_seg_info.file.1),
            size_def(ui, ph_child_seg_info.mem.used_total),
            ph_child.offset - ph_parent.offset,
            ph_child.mem_size,
            ph_parent.mem_size,
            view::BAR_MEM_COLOR,
        );
    }
}

fn section_header_children(
    ui: &mut egui::Ui,
    parent_ix: usize,
    program_headers: &[ProgramHeader],
    section_headers: &[SectionHeader],
    info_cache: &ElfBinaryInfoCache,
) {
    let mut sh_children = Vec::new();
    for child in &info_cache.pt_load_childs[parent_ix] {
        match child {
            PtLoadChild::SectionHeader(k) => sh_children.push(k),
            _ => { /* ignore */ }
        }
    }

    if sh_children.is_empty() {
        return;
    }

    ui.separator();
    nested_heading(ui, &format!("Section headers: {}", sh_children.len()));

    let ph_parent = &program_headers[parent_ix];

    for sh_ix in sh_children {
        let sh_child = &section_headers[*sh_ix];
        let sh_child_seg_info = &info_cache.sec_headers[*sh_ix];
        nested_row(
            ui,
            12.0,
            &sh_child.name,
            size_def(ui, sh_child_seg_info.file.1),
            size_def(ui, sh_child_seg_info.mem.used_total),
            sh_child.offset - ph_parent.offset,
            sh_child.size,
            ph_parent.mem_size,
            view::BAR_MEM_COLOR,
        );
    }
}

fn other_header_children(
    ui: &mut egui::Ui,
    parent_ix: usize,
    binary: &ElfBinary,
    info_cache: &ElfBinaryInfoCache,
) {
    if let Some(header_ix) = info_cache.elf_header_loaded_with
        && header_ix == parent_ix
    {
        let header_size = binary.header.header_size as u64;
        let ph_parent = &binary.program_header_table[parent_ix];

        ui.separator();
        nested_heading(ui, "Other: 1");
        nested_row(
            ui,
            12.0,
            "ELF header",
            size_def(ui, header_size),
            size_def(ui, header_size),
            0,
            header_size,
            ph_parent.mem_size,
            view::BAR_MEM_COLOR,
        );
    }
}

fn size_def(ui: &egui::Ui, v: u64) -> (String, Color32) {
    let text_color = ui.visuals().text_color();
    let color = if v == 0 {
        view::BAR_DIM_TEXT
    } else {
        text_color
    };
    (format_size(v), color)
}

const SIZE_COL: f32 = 58.0;
const LINE_COLOR: Color32 = Color32::from_gray(58); // #3a3a3a

/// "Program headers: 1 ───────── file  mem"
fn nested_heading(ui: &mut egui::Ui, title: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(12.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // right to left, so mem comes first
            size_cell(ui, "mem".to_owned(), view::BAR_MEM_COLOR);
            let file_text = size_cell(ui, "file".to_owned(), view::BAR_FILE_COLOR);

            // the line takes the width that is left
            let gap = ui.spacing().item_spacing.x;
            let (rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), ui.spacing().interact_size.y),
                Sense::hover(),
            );
            ui.painter().hline(
                rect.left()..=(file_text.left() - gap),
                rect.center().y,
                egui::Stroke::new(1.0, LINE_COLOR),
            );
        });
    });
}

fn nested_row(
    ui: &mut egui::Ui,
    indent: f32,
    name: &str,
    file: (String, Color32),
    mem: (String, Color32),
    offset: u64,
    size: u64,
    total: u64,
    color: Color32,
) {
    ui.horizontal(|ui| {
        ui.add_space(indent);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // right to left, so mem comes first
            size_cell(ui, mem.0, mem.1);
            size_cell(ui, file.0, file.1);

            // the name gets whatever width is left
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(name).font(FontId::monospace(view::BAR_FONT_SIZE)),
                    )
                    .truncate(),
                );
            });
        });
    });

    nested_bar(ui, indent, offset, size, total, color);
}

fn nested_bar(ui: &mut egui::Ui, indent: f32, offset: u64, size: u64, total: u64, color: Color32) {
    let (mut track, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
    track.min.x += indent;

    ui.painter().rect_filled(track, 1.0, Color32::from_gray(44));
    if total == 0 || size == 0 {
        return;
    }
    let scale = track.width() / total as f32;
    let width = (size as f32 * scale).max(2.0).min(track.width());
    let left = (track.left() + offset as f32 * scale).min(track.right() - width);
    let bar = egui::Rect::from_min_size(
        egui::pos2(left, track.top()),
        Vec2::new(width, track.height()),
    );
    ui.painter().rect_filled(bar, 1.0, color);
}

fn size_cell(ui: &mut egui::Ui, text: String, color: Color32) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(SIZE_COL, ui.spacing().interact_size.y),
        Sense::hover(),
    );
    ui.painter().text(
        rect.right_center(),
        egui::Align2::RIGHT_CENTER,
        text,
        FontId::monospace(view::BAR_FONT_SIZE),
        color,
    )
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
            view::BAR_SLACK_COLOR,
            "slack",
            "Allocated by p_align, but not used",
        );
    });
}

/// "Other sections ─────────────"
fn group_separator(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .size(13.0)
                .color(Color32::from_gray(216)), // #d8d8d8
        );
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), ui.spacing().interact_size.y),
            Sense::hover(),
        );
        ui.painter().hline(
            rect.x_range(),
            rect.center().y,
            egui::Stroke::new(1.0, Color32::from_gray(110)), // #6e6e6e
        );
    });
    ui.add_space(2.0);
}

fn slack_line(ui: &mut egui::Ui, other: String, may_slack: Option<u64>) {
    let text = |s: String, color: Color32| {
        RichText::new(s)
            .font(FontId::monospace(view::BAR_FONT_SIZE))
            .color(color)
    };

    egui::Sides::new().show(
        ui,
        |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.label(text(other, view::BAR_DIM_TEXT));
        },
        |ui| {
            if let Some(slack) = may_slack
                && slack > 0
            {
                // right to left, so the value comes first
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(text(view::format_size(slack), view::BAR_SLACK_COLOR))
                    .on_hover_text(format!(
                        "{slack} B allocated by page rounding, but not part of the segment"
                    ));
                ui.label(text("slack".to_owned(), view::BAR_SLACK_COLOR));
            }
        },
    );
}

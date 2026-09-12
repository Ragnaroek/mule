use egui::{Frame, Margin};
use mule_elf::ElfBinary;

use crate::view::{BinaryViewWidget, TileWidget};

const SIDE_SEG_MARGIN: i8 = 8;

pub struct ElfViewWidget {
    binary: ElfBinary,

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

        ElfViewWidget {
            binary,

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
                                ui.label(&format!("type: {:?}", prog_header.p_type));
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
                                ui.label(&format!("type: {:?}", sec_header.s_type));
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

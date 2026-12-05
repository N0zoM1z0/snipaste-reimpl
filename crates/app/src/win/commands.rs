//! Other commands (groups, whiteboard, recognition, printing…). Filled in by P4/P5.

use std::path::PathBuf;

use sp_image::Image;

pub fn run(_c: sp_cli::Command) {}

pub fn copy_files(_paths: &[PathBuf]) {}

pub fn print_image(_img: Image) {}

pub fn ocr_image(_img: Image) {}

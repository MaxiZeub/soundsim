//! soundsim-core : moteur de simulation (caissons, système, propagation 3D).
//! Toutes les grandeurs en SI (m, s, kg, Pa, Ω), sauf mention contraire.
pub mod acoustics;
pub mod build;
pub mod curves;
pub mod datasheet;
pub mod driver;
pub mod enclosure;
pub mod fdtd;
#[cfg(feature = "gpu")]
pub mod fdtd_gpu;
pub mod field;
pub mod filter;
pub mod freq;
pub mod hornresp;
pub mod ism;
pub mod pdfread;
pub mod stl;
pub mod system;
pub mod tools;

pub use num_complex::Complex64 as C64;

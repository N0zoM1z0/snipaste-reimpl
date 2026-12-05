//! Binary formats: Qt `QDataStream` primitives ([`datastream`]), the
//! reference's history, restore and group records ([`reference`],
//! read-only) and a small ZIP archive module ([`zip`]).

pub mod datastream;
pub mod reference;
pub mod refscene;
pub mod zip;

#[cfg(test)]
mod tests;

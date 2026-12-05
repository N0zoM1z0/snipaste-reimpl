//! Binary formats: Qt `QDataStream` primitives ([`datastream`]) and the
//! reference's history, restore and group records ([`reference`], read-only).

pub mod datastream;
pub mod reference;

#[cfg(test)]
mod tests;

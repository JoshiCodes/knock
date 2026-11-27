//! Code snippets for a prepared request and Postman collection export.

pub mod postman;
pub mod snippet;

pub use postman::export_postman;
pub use snippet::{snippet, Lang};

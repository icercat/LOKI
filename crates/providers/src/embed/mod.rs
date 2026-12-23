//! Embedders: what decides which memories resemble a message.

mod lexical;
mod openai;

pub use lexical::Lexical;
pub use openai::{OpenAiEmbedder, OpenAiEmbedderConfig};

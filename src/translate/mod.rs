//! Anthropic Messages <-> OpenAI Chat Completions, request and response,
//! including streaming. Only used when a request fails over to an
//! OpenAI-compatible provider; Claude traffic is never rewritten.

mod request;
mod response;
mod sse;
mod stream;
mod usage;

pub use request::request_to_openai;
pub use response::response_from_openai;
pub use sse::{LineBuf, UsageSniffer};
pub use stream::StreamConverter;
pub use usage::{anthropic_usage, openai_usage, Tokens};

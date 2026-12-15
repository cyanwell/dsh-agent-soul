//! 会话与帧（DESIGN.md §2.10「帧格式」、§5.2「翻页不碰图片」、§6.1）。
//!
//! - 帧格式与桌面版一致（`session/frame.mjs`）：`{seq, t, type, …}`，JSONL 一行一帧；
//!   不认识的字段原样收下、原样写回（[`Frame::fields`]）。
//! - 会话头（第 0 帧）多一个 `actorUuid`：手机端的会话 id 是 `s_` + 16 位十六进制，账本却要规范 UUID，
//!   所以每个会话在头里记一个自己的写入者身份。桌面版建的会话没有这个字段，按会话 id 推一个固定的出来。
//! - `frames.jsonl` 是权威源，只追加；`index.jsonl` 是衍生物（每帧的字节偏移、长度、类型、预览、图片张数），
//!   删掉可以从 frames.jsonl 逐字节重建（见 `authority::REBUILDERS`）。

pub mod frame;
pub mod images;
pub mod store;
pub mod timetravel;
pub mod title;

pub use frame::{Frame, FrameType};
pub use store::{FrameLite, IndexLine, Page, SessionMeta, SessionStore};

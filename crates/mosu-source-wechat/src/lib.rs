//! WeChat PC/Linux data source adapter (DB merge, zstd/protobuf/XML, moments).

pub mod dataset;
pub mod media;
pub mod msgparse;

pub const CRATE_NAME: &str = "mosu-source-wechat";

pub use dataset::{WeChatConfig, WeChatDataSource};
pub use media::{
    DEFAULT_XOR_KEY, FileMatchResult, MediaStore, V2_MAGIC, convert_wxgf_to_png, decode_image,
    decode_v0, decode_v0_with_key, decode_v2, decode_v2_with_xor, decrypt_emoticon,
    derive_emoticon_key, detect_v0_xor_key, find_emoticon_seed, mime_from_ext, sniff_ext,
    verify_emoticon_seed, verify_emoticon_seed_hex,
};
pub use msgparse::{
    PackedInfo, ParsedMessage, PbValue, T_APPMSG, T_EMOJI, T_IMAGE, T_SYS, T_TEXT, T_VIDEO,
    T_VOICE, ZSTD_MAGIC, decompress, parse_message, parse_message_detail, parse_packed, parse_pb,
    readable_from_xml, split_sender_prefix, strip_sender_prefix, xml_attr, xml_tag_text,
};

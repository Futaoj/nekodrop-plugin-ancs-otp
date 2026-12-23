// SPDX-License-Identifier: GPL-2.0-only
//! Pure Apple Notification Center Service (ANCS) binary codecs.
//!
//! This module performs no I/O and keeps no global state. The BLE worker owns
//! connections and feeds notification-source bytes and data-source fragments to
//! these types.

use std::fmt;

/// ANCS primary service UUID (canonical lowercase form).
pub const ANCS_SERVICE_UUID: &str = "7905f431-b5ce-4e99-a40f-4b1e122d00d0";
/// Notification Source characteristic UUID.
pub const NOTIFICATION_SOURCE_UUID: &str = "9fbf120d-6301-42d9-8c58-25e699a21dbd";
/// Control Point characteristic UUID.
pub const CONTROL_POINT_UUID: &str = "69d1d8f3-45e1-49a8-9821-9bbdfdaad9d9";
/// Data Source characteristic UUID.
pub const DATA_SOURCE_UUID: &str = "22eac6e9-24d6-4bb5-be44-b36ace7c7bfb";

/// EventID: a new notification was added.
pub const EVENT_ID_ADDED: u8 = 0;
/// EventFlags: silent notification.
#[allow(dead_code)]
pub const FLAG_SILENT: u8 = 0x01;
/// EventFlags: important notification.
#[allow(dead_code)]
pub const FLAG_IMPORTANT: u8 = 0x02;
/// EventFlags: notification existed before this ANCS connection.
pub const FLAG_PRE_EXISTING: u8 = 0x04;
/// GetNotificationAttributes command id.
pub const CMD_GET_NOTIFICATION_ATTRIBUTES: u8 = 0x00;
/// Attribute id: application identifier.
pub const ATTR_APP_IDENTIFIER: u8 = 0;
/// Attribute id: title.
pub const ATTR_TITLE: u8 = 1;
/// Attribute id: subtitle.
pub const ATTR_SUBTITLE: u8 = 2;
/// Attribute id: message.
pub const ATTR_MESSAGE: u8 = 3;

/// Requested title/subtitle length limit.
pub const MAX_TITLE_BYTES: usize = 128;
/// Requested subtitle length limit.
pub const MAX_SUBTITLE_BYTES: usize = 128;
/// Requested message length limit.
pub const MAX_MESSAGE_BYTES: usize = 512;
/// Defensive cap for the application identifier. The request has no max-length
/// field, so the decoder still has to bound it before buffering.
pub const MAX_APP_ID_BYTES: usize = 256;

/// Upper bound for one serialized GetNotificationAttributes response:
/// command id, UID, and four [id, length little-endian, bytes] attributes.
pub const MAX_RESPONSE_BYTES: usize = 5
    + (3 + MAX_APP_ID_BYTES)
    + (3 + MAX_TITLE_BYTES)
    + (3 + MAX_SUBTITLE_BYTES)
    + (3 + MAX_MESSAGE_BYTES);

/// The four text attributes requested from the ANCS Data Source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AncsNotification {
    pub uid: u32,
    pub app_id: String,
    pub title: String,
    pub subtitle: String,
    pub message: String,
}

/// One decoded 8-byte Notification Source frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationSource {
    pub event_id: u8,
    pub event_flags: u8,
    pub category_id: u8,
    pub uid: u32,
    /// Category count, as carried by byte 3 of the Notification Source frame.
    pub category_count: u8,
}

impl NotificationSource {
    /// Parses exactly one Notification Source notification (8 little-endian bytes).
    pub fn parse(bytes: &[u8]) -> Result<Self, AncsError> {
        if bytes.len() != 8 {
            return Err(AncsError::InvalidNotificationSourceLength(bytes.len()));
        }
        Ok(Self {
            event_id: bytes[0],
            event_flags: bytes[1],
            category_id: bytes[2],
            category_count: bytes[3],
            uid: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        })
    }

    /// True only for a newly added notification that is not pre-existing.
    ///
    /// Pre-existing notifications are replayed by iOS after every reconnect; they
    /// must never trigger a fresh clipboard write or popup.
    pub fn is_actionable(&self) -> bool {
        self.event_id == EVENT_ID_ADDED && (self.event_flags & FLAG_PRE_EXISTING) == 0
    }

    /// Convenience parser for the common added-and-not-preexisting filter.
    #[allow(dead_code)]
    pub fn parse_actionable(bytes: &[u8]) -> Option<Self> {
        Self::parse(bytes).ok().filter(Self::is_actionable)
    }
}

/// Encodes GetNotificationAttributes for app id, title, subtitle and message.
///
/// Layout: command id, UID (LE u32), then attribute 0 (no length), attribute 1
/// (max 128), attribute 2 (max 128), attribute 3 (max 512).
pub fn encode_get_notification_attributes(uid: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(15);
    out.push(CMD_GET_NOTIFICATION_ATTRIBUTES);
    out.extend_from_slice(&uid.to_le_bytes());
    out.push(ATTR_APP_IDENTIFIER);
    out.push(ATTR_TITLE);
    out.extend_from_slice(&(MAX_TITLE_BYTES as u16).to_le_bytes());
    out.push(ATTR_SUBTITLE);
    out.extend_from_slice(&(MAX_SUBTITLE_BYTES as u16).to_le_bytes());
    out.push(ATTR_MESSAGE);
    out.extend_from_slice(&(MAX_MESSAGE_BYTES as u16).to_le_bytes());
    out
}

/// Result of feeding one BLE Data Source value into the reassembler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataSourceProgress {
    Incomplete,
    Complete(AncsNotification),
}

/// Incrementally reassembles one serialized ANCS Data Source response.
#[derive(Debug, Default)]
pub struct DataSourceAssembler {
    buffer: Vec<u8>,
    expected_uid: Option<u32>,
}

impl DataSourceAssembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a new serialized response. Any previous partial bytes are dropped.
    pub fn begin(&mut self, uid: u32) {
        self.buffer.clear();
        self.expected_uid = Some(uid);
    }

    /// Drops all partial state, for example after a request timeout.
    pub fn reset(&mut self) {
        self.buffer.clear();
        self.expected_uid = None;
    }

    pub fn is_active(&self) -> bool {
        self.expected_uid.is_some()
    }

    #[allow(dead_code)]
    pub fn buffered_bytes(&self) -> usize {
        self.buffer.len()
    }

    /// Appends one BLE fragment (20-185 bytes is typical) and parses as much as
    /// is currently available. All error paths clear the assembler.
    pub fn push(&mut self, fragment: &[u8]) -> Result<DataSourceProgress, AncsError> {
        let Some(uid) = self.expected_uid else {
            return Err(AncsError::NoActiveRequest);
        };
        if fragment.is_empty() {
            return Ok(DataSourceProgress::Incomplete);
        }
        if self.buffer.len().saturating_add(fragment.len()) > MAX_RESPONSE_BYTES {
            self.reset();
            return Err(AncsError::ResponseTooLarge(MAX_RESPONSE_BYTES));
        }
        self.buffer.extend_from_slice(fragment);

        match parse_data_source_prefix(&self.buffer, uid) {
            Ok(Some(notification)) => {
                self.reset();
                Ok(DataSourceProgress::Complete(notification))
            }
            Ok(None) => Ok(DataSourceProgress::Incomplete),
            Err(error) => {
                self.reset();
                Err(error)
            }
        }
    }
}

fn max_attribute_bytes(attribute: u8) -> Option<usize> {
    match attribute {
        ATTR_APP_IDENTIFIER => Some(MAX_APP_ID_BYTES),
        ATTR_TITLE => Some(MAX_TITLE_BYTES),
        ATTR_SUBTITLE => Some(MAX_SUBTITLE_BYTES),
        ATTR_MESSAGE => Some(MAX_MESSAGE_BYTES),
        _ => None,
    }
}

fn parse_data_source_prefix(
    bytes: &[u8],
    expected_uid: u32,
) -> Result<Option<AncsNotification>, AncsError> {
    // The response starts with command id 0x00 and a four-byte UID. Wait until
    // those five bytes have arrived before validating either field.
    if bytes.len() < 5 {
        return Ok(None);
    }
    if bytes[0] != CMD_GET_NOTIFICATION_ATTRIBUTES {
        return Err(AncsError::UnexpectedCommand(bytes[0]));
    }
    let uid = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
    if uid != expected_uid {
        return Err(AncsError::UidMismatch {
            expected: expected_uid,
            actual: uid,
        });
    }

    let mut app_id = None;
    let mut title = None;
    let mut subtitle = None;
    let mut message = None;
    let mut seen = 0u8;
    let mut pos = 5usize;

    loop {
        if pos == bytes.len() {
            return Ok(None);
        }
        if bytes.len() - pos < 3 {
            return Ok(None);
        }
        let attribute = bytes[pos];
        let length = u16::from_le_bytes([bytes[pos + 1], bytes[pos + 2]]) as usize;
        let Some(maximum) = max_attribute_bytes(attribute) else {
            return Err(AncsError::UnknownAttribute(attribute));
        };
        if length > maximum {
            return Err(AncsError::FieldTooLong {
                attribute,
                length,
                maximum,
            });
        }
        let mask = 1u8 << attribute;
        if seen & mask != 0 {
            return Err(AncsError::DuplicateAttribute(attribute));
        }
        let data_start = pos + 3;
        let Some(data_end) = data_start.checked_add(length) else {
            return Err(AncsError::ResponseTooLarge(MAX_RESPONSE_BYTES));
        };
        if data_end > bytes.len() {
            // The length is valid and bounded, so keep waiting for the rest of
            // this attribute across additional BLE notifications.
            return Ok(None);
        }
        let text = decode_ancs_string(&bytes[data_start..data_end]);
        match attribute {
            ATTR_APP_IDENTIFIER => app_id = Some(text),
            ATTR_TITLE => title = Some(text),
            ATTR_SUBTITLE => subtitle = Some(text),
            ATTR_MESSAGE => message = Some(text),
            _ => unreachable!("attribute was validated above"),
        }
        seen |= mask;
        pos = data_end;

        if seen == 0x0f {
            if pos != bytes.len() {
                return Err(AncsError::TrailingBytes(bytes.len() - pos));
            }
            return Ok(Some(AncsNotification {
                uid,
                app_id: app_id.unwrap_or_default(),
                title: title.unwrap_or_default(),
                subtitle: subtitle.unwrap_or_default(),
                message: message.unwrap_or_default(),
            }));
        }
    }
}

/// ANCS strings are NUL-terminated; trimming trailing NULs also handles a
/// fragment that truncated just after the terminator. Invalid UTF-8 is replaced
/// rather than aborting the whole notification.
fn decode_ancs_string(bytes: &[u8]) -> String {
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == 0 {
        end -= 1;
    }
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Errors from the ANCS codec. Every error is safe to log without user content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AncsError {
    InvalidNotificationSourceLength(usize),
    NoActiveRequest,
    ResponseTooLarge(usize),
    UnexpectedCommand(u8),
    UidMismatch {
        expected: u32,
        actual: u32,
    },
    UnknownAttribute(u8),
    DuplicateAttribute(u8),
    FieldTooLong {
        attribute: u8,
        length: usize,
        maximum: usize,
    },
    TrailingBytes(usize),
}

impl fmt::Display for AncsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidNotificationSourceLength(length) => {
                write!(f, "notification source must be 8 bytes, got {length}")
            }
            Self::NoActiveRequest => write!(f, "no active data source request"),
            Self::ResponseTooLarge(limit) => write!(f, "response exceeds {limit} bytes"),
            Self::UnexpectedCommand(command) => write!(f, "unexpected command {command:#04x}"),
            Self::UidMismatch { expected, actual } => {
                write!(
                    f,
                    "uid mismatch: expected {expected:#010x}, got {actual:#010x}"
                )
            }
            Self::UnknownAttribute(attribute) => write!(f, "unknown attribute {attribute}"),
            Self::DuplicateAttribute(attribute) => write!(f, "duplicate attribute {attribute}"),
            Self::FieldTooLong {
                attribute,
                length,
                maximum,
            } => write!(
                f,
                "attribute {attribute} is {length} bytes, limit {maximum}"
            ),
            Self::TrailingBytes(count) => write!(f, "{count} trailing bytes after attributes"),
        }
    }
}

impl std::error::Error for AncsError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification() -> AncsNotification {
        AncsNotification {
            uid: 0x0102_0304,
            app_id: "com.apple.MobileSMS".into(),
            title: "Bank".into(),
            subtitle: "Alert".into(),
            message: "Code 123456".into(),
        }
    }

    fn ds_attribute(attribute: u8, data: &[u8]) -> Vec<u8> {
        let mut out = vec![attribute];
        out.extend_from_slice(&(data.len() as u16).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    fn ds_response(uid: u32, fields: &[(u8, &[u8])]) -> Vec<u8> {
        let mut out = vec![CMD_GET_NOTIFICATION_ATTRIBUTES];
        out.extend_from_slice(&uid.to_le_bytes());
        for (attribute, data) in fields {
            out.extend_from_slice(&ds_attribute(*attribute, data));
        }
        out
    }

    #[test]
    fn uuids_are_the_canonical_ancs_values() {
        assert_eq!(ANCS_SERVICE_UUID, "7905f431-b5ce-4e99-a40f-4b1e122d00d0");
        assert_eq!(
            NOTIFICATION_SOURCE_UUID,
            "9fbf120d-6301-42d9-8c58-25e699a21dbd"
        );
        assert_eq!(CONTROL_POINT_UUID, "69d1d8f3-45e1-49a8-9821-9bbdfdaad9d9");
        assert_eq!(DATA_SOURCE_UUID, "22eac6e9-24d6-4bb5-be44-b36ace7c7bfb");
    }

    #[test]
    fn parses_an_added_notification_source_frame() {
        let bytes = [0, FLAG_IMPORTANT, 4, 2, 0x78, 0x56, 0x34, 0x12];
        let event = NotificationSource::parse(&bytes).unwrap();
        assert_eq!(event.event_id, EVENT_ID_ADDED);
        assert_eq!(event.event_flags, FLAG_IMPORTANT);
        assert_eq!(event.category_id, 4);
        assert_eq!(event.category_count, 2);
        assert_eq!(event.uid, 0x1234_5678);
        assert!(event.is_actionable());
    }

    #[test]
    fn rejects_notification_source_with_wrong_length() {
        assert_eq!(
            NotificationSource::parse(&[0; 7]),
            Err(AncsError::InvalidNotificationSourceLength(7))
        );
        assert!(NotificationSource::parse(&[0; 9]).is_err());
        assert!(NotificationSource::parse(&[]).is_err());
    }

    #[test]
    fn filters_preexisting_notification_even_with_added_event() {
        let bytes = [0, FLAG_PRE_EXISTING | FLAG_SILENT, 4, 0, 1, 0, 0, 0];
        let event = NotificationSource::parse(&bytes).unwrap();
        assert_eq!(event.event_id, EVENT_ID_ADDED);
        assert!(!event.is_actionable());
        assert!(NotificationSource::parse_actionable(&bytes).is_none());
    }

    #[test]
    fn ignores_modified_and_removed_events() {
        for event_id in [1, 2] {
            let bytes = [event_id, 0, 0, 0, 1, 0, 0, 0];
            let event = NotificationSource::parse(&bytes).unwrap();
            assert!(!event.is_actionable());
            assert!(NotificationSource::parse_actionable(&bytes).is_none());
        }
    }

    #[test]
    fn encodes_control_point_with_required_attributes_and_limits() {
        let encoded = encode_get_notification_attributes(0x1234_5678);
        assert_eq!(
            encoded,
            vec![
                0x00, 0x78, 0x56, 0x34, 0x12, 0x00, 0x01, 0x80, 0x00, 0x02, 0x80, 0x00, 0x03, 0x00,
                0x02,
            ]
        );
        assert_eq!(
            &encoded[5..],
            &[0x00, 0x01, 0x80, 0x00, 0x02, 0x80, 0x00, 0x03, 0x00, 0x02]
        );
    }

    #[test]
    fn reassembles_a_complete_single_packet_response() {
        let n = notification();
        let bytes = ds_response(
            n.uid,
            &[
                (ATTR_APP_IDENTIFIER, b"com.apple.MobileSMS\0"),
                (ATTR_TITLE, b"Bank\0"),
                (ATTR_SUBTITLE, b"Alert\0"),
                (ATTR_MESSAGE, b"Code 123456\0"),
            ],
        );
        let mut assembler = DataSourceAssembler::new();
        assembler.begin(n.uid);
        assert_eq!(
            assembler.push(&bytes).unwrap(),
            DataSourceProgress::Complete(n)
        );
        assert!(!assembler.is_active());
        assert_eq!(assembler.buffered_bytes(), 0);
    }

    #[test]
    fn reassembles_many_mtu_sized_fragments() {
        let n = AncsNotification {
            uid: 0xdead_beef,
            app_id: "com.apple.MobileSMS".into(),
            title: "招商银行".into(),
            subtitle: "交易通知".into(),
            message: "您的验证码是 492013，5分钟内有效。请勿向任何人泄露。".into(),
        };
        let bytes = ds_response(
            n.uid,
            &[
                (ATTR_APP_IDENTIFIER, n.app_id.as_bytes()),
                (ATTR_TITLE, n.title.as_bytes()),
                (ATTR_SUBTITLE, n.subtitle.as_bytes()),
                (ATTR_MESSAGE, n.message.as_bytes()),
            ],
        );
        let mut assembler = DataSourceAssembler::new();
        assembler.begin(n.uid);
        for chunk in bytes.chunks(20) {
            let progress = assembler.push(chunk).unwrap();
            if matches!(progress, DataSourceProgress::Complete(_)) {
                assert_eq!(progress, DataSourceProgress::Complete(n.clone()));
                return;
            }
        }
        panic!("response did not complete");
    }

    #[test]
    fn reassembles_one_byte_at_a_time_and_strips_nul() {
        let bytes = ds_response(
            7,
            &[
                (ATTR_APP_IDENTIFIER, b"app.id\0"),
                (ATTR_TITLE, b"T\0"),
                (ATTR_SUBTITLE, b"\0"),
                (ATTR_MESSAGE, b"M\0"),
            ],
        );
        let mut assembler = DataSourceAssembler::new();
        assembler.begin(7);
        let mut final_progress = None;
        for byte in &bytes {
            match assembler.push(std::slice::from_ref(byte)).unwrap() {
                DataSourceProgress::Incomplete => {}
                done => final_progress = Some(done),
            }
        }
        assert_eq!(
            final_progress,
            Some(DataSourceProgress::Complete(AncsNotification {
                uid: 7,
                app_id: "app.id".into(),
                title: "T".into(),
                subtitle: String::new(),
                message: "M".into(),
            }))
        );
    }

    #[test]
    fn accepts_reordered_attributes() {
        let bytes = ds_response(
            1,
            &[
                (ATTR_MESSAGE, b"123456"),
                (ATTR_SUBTITLE, b"sub"),
                (ATTR_TITLE, b"title"),
                (ATTR_APP_IDENTIFIER, b"app"),
            ],
        );
        let mut assembler = DataSourceAssembler::new();
        assembler.begin(1);
        assert_eq!(
            assembler.push(&bytes).unwrap(),
            DataSourceProgress::Complete(AncsNotification {
                uid: 1,
                app_id: "app".into(),
                title: "title".into(),
                subtitle: "sub".into(),
                message: "123456".into(),
            })
        );
    }

    #[test]
    fn lossy_utf8_is_safe_and_does_not_abort() {
        let bytes = ds_response(
            2,
            &[
                (ATTR_APP_IDENTIFIER, b"app"),
                (ATTR_TITLE, b"\xffbad"),
                (ATTR_SUBTITLE, b""),
                (ATTR_MESSAGE, b"1234"),
            ],
        );
        let mut assembler = DataSourceAssembler::new();
        assembler.begin(2);
        match assembler.push(&bytes).unwrap() {
            DataSourceProgress::Complete(n) => assert!(n.title.contains('\u{fffd}')),
            other => panic!("unexpected progress: {other:?}"),
        }
    }

    #[test]
    fn waits_for_declared_field_across_fragments() {
        let bytes = ds_response(
            3,
            &[
                (ATTR_APP_IDENTIFIER, b"app"),
                (ATTR_TITLE, b"my title"),
                (ATTR_SUBTITLE, b""),
                (ATTR_MESSAGE, b"123456"),
            ],
        );
        let split = bytes.len() - 3;
        let mut assembler = DataSourceAssembler::new();
        assembler.begin(3);
        assert_eq!(
            assembler.push(&bytes[..split]).unwrap(),
            DataSourceProgress::Incomplete
        );
        assert!(assembler.is_active());
        assert_eq!(
            assembler.push(&bytes[split..]).unwrap(),
            DataSourceProgress::Complete(AncsNotification {
                uid: 3,
                app_id: "app".into(),
                title: "my title".into(),
                subtitle: String::new(),
                message: "123456".into(),
            })
        );
    }

    #[test]
    fn resets_after_uid_mismatch_command_error_and_trailing_bytes() {
        let cases: Vec<(Vec<u8>, AncsError)> = vec![
            (
                ds_response(
                    2,
                    &[
                        (ATTR_APP_IDENTIFIER, b"app"),
                        (ATTR_TITLE, b"t"),
                        (ATTR_SUBTITLE, b"s"),
                        (ATTR_MESSAGE, b"m"),
                    ],
                ),
                AncsError::UidMismatch {
                    expected: 1,
                    actual: 2,
                },
            ),
            (vec![0x7f, 1, 0, 0, 0], AncsError::UnexpectedCommand(0x7f)),
            (
                {
                    let mut b = ds_response(
                        1,
                        &[
                            (ATTR_APP_IDENTIFIER, b"app"),
                            (ATTR_TITLE, b"t"),
                            (ATTR_SUBTITLE, b"s"),
                            (ATTR_MESSAGE, b"m"),
                        ],
                    );
                    b.push(0xaa);
                    b
                },
                AncsError::TrailingBytes(1),
            ),
        ];
        for (bytes, expected) in cases {
            let mut assembler = DataSourceAssembler::new();
            assembler.begin(1);
            assert_eq!(assembler.push(&bytes), Err(expected));
            assert!(!assembler.is_active());
            assert_eq!(assembler.buffered_bytes(), 0);
            assert_eq!(assembler.push(&[0]), Err(AncsError::NoActiveRequest));
        }
    }

    #[test]
    fn rejects_unknown_duplicate_and_oversized_fields_and_resets() {
        let mut unknown = vec![0, 1, 0, 0, 0];
        unknown.extend_from_slice(&ds_attribute(9, b"x"));
        let mut assembler = DataSourceAssembler::new();
        assembler.begin(1);
        assert_eq!(
            assembler.push(&unknown),
            Err(AncsError::UnknownAttribute(9))
        );
        assert!(!assembler.is_active());

        let mut duplicate = vec![0, 1, 0, 0, 0];
        duplicate.extend_from_slice(&ds_attribute(ATTR_TITLE, b"a"));
        duplicate.extend_from_slice(&ds_attribute(ATTR_TITLE, b"b"));
        assembler.begin(1);
        assert_eq!(
            assembler.push(&duplicate),
            Err(AncsError::DuplicateAttribute(ATTR_TITLE))
        );

        let mut oversized = vec![0, 1, 0, 0, 0];
        let mut header = vec![ATTR_MESSAGE];
        header.extend_from_slice(&((MAX_MESSAGE_BYTES + 1) as u16).to_le_bytes());
        oversized.extend_from_slice(&header);
        assembler.begin(1);
        assert_eq!(
            assembler.push(&oversized),
            Err(AncsError::FieldTooLong {
                attribute: ATTR_MESSAGE,
                length: MAX_MESSAGE_BYTES + 1,
                maximum: MAX_MESSAGE_BYTES,
            })
        );
        assert!(!assembler.is_active());
    }

    #[test]
    fn rejects_strings_beyond_the_defensive_buffer_cap() {
        let mut assembler = DataSourceAssembler::new();
        assembler.begin(1);
        let huge = vec![0u8; MAX_RESPONSE_BYTES + 1];
        assert_eq!(
            assembler.push(&huge),
            Err(AncsError::ResponseTooLarge(MAX_RESPONSE_BYTES))
        );
        assert!(!assembler.is_active());
        assert_eq!(assembler.buffered_bytes(), 0);
    }

    #[test]
    fn timeout_style_reset_drops_partial_response_and_late_fragment_is_ignored() {
        let bytes = ds_response(
            4,
            &[
                (ATTR_APP_IDENTIFIER, b"app"),
                (ATTR_TITLE, b"title"),
                (ATTR_SUBTITLE, b"sub"),
                (ATTR_MESSAGE, b"123456"),
            ],
        );
        let mut assembler = DataSourceAssembler::new();
        assembler.begin(4);
        assert_eq!(
            assembler.push(&bytes[..10]).unwrap(),
            DataSourceProgress::Incomplete
        );
        assembler.reset();
        assert_eq!(
            assembler.push(&bytes[10..]),
            Err(AncsError::NoActiveRequest)
        );
        assert_eq!(assembler.buffered_bytes(), 0);
    }

    #[test]
    fn empty_fragment_is_ignored_while_waiting() {
        let mut assembler = DataSourceAssembler::new();
        assembler.begin(5);
        assert_eq!(assembler.push(&[]).unwrap(), DataSourceProgress::Incomplete);
        assert!(assembler.is_active());
    }
}

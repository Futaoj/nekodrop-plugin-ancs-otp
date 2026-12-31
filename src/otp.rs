// SPDX-License-Identifier: GPL-2.0-only
//! High-precision Chinese/English one-time-password extraction.
//!
//! The engine is deliberately pure: it accepts an ANCS notification and only
//! returns a small OtpMatch. No content is logged or persisted here.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::ancs::AncsNotification;

/// Bundle id used by Apple's Messages app on iPhone.
pub const SMS_APP_ID: &str = "com.apple.MobileSMS";
/// A duplicate within this window is suppressed in memory.
pub const DEDUP_WINDOW: Duration = Duration::from_secs(60);

/// The only data returned from the extraction engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtpMatch {
    pub code: String,
    pub sender: String,
    pub app_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeywordStrength {
    Strong,
    Medium,
    Weak,
}

#[derive(Debug, Clone, Copy)]
struct KeywordDef {
    text: &'static str,
    strength: KeywordStrength,
    ascii: bool,
}

const STRONG: KeywordStrength = KeywordStrength::Strong;
const MEDIUM: KeywordStrength = KeywordStrength::Medium;
const WEAK: KeywordStrength = KeywordStrength::Weak;

const KEYWORDS: &[KeywordDef] = &[
    KeywordDef {
        text: "验证码",
        strength: STRONG,
        ascii: false,
    },
    KeywordDef {
        text: "校验码",
        strength: STRONG,
        ascii: false,
    },
    KeywordDef {
        text: "动态码",
        strength: STRONG,
        ascii: false,
    },
    KeywordDef {
        text: "动态密码",
        strength: STRONG,
        ascii: false,
    },
    KeywordDef {
        text: "安全码",
        strength: STRONG,
        ascii: false,
    },
    KeywordDef {
        text: "登录码",
        strength: STRONG,
        ascii: false,
    },
    KeywordDef {
        text: "确认码",
        strength: STRONG,
        ascii: false,
    },
    KeywordDef {
        text: "一次性密码",
        strength: STRONG,
        ascii: false,
    },
    KeywordDef {
        text: "认证码",
        strength: STRONG,
        ascii: false,
    },
    KeywordDef {
        text: "短信码",
        strength: STRONG,
        ascii: false,
    },
    KeywordDef {
        text: "口令",
        strength: MEDIUM,
        ascii: false,
    },
    KeywordDef {
        text: "verification code",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "security code",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "one-time code",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "one-time password",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "one time code",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "one time password",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "passcode",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "login code",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "auth code",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "authentication code",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "confirm code",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "confirmation code",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "2fa",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "otp",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "pin code",
        strength: STRONG,
        ascii: true,
    },
    KeywordDef {
        text: "code is",
        strength: WEAK,
        ascii: true,
    },
    KeywordDef {
        text: "code:",
        strength: WEAK,
        ascii: true,
    },
];

const PICKUP_TERMS: &[&str] = &[
    "取件码",
    "驿站",
    "丰巢",
    "菜鸟",
    "快递",
    "提货码",
    "核销码",
    "排号",
    "pickup code",
    "pick-up code",
    "pickup",
    "parcel",
    "courier",
    "collection code",
    "locker code",
    "delivery code",
];

const PICKUP_LABELS: &[&str] = &[
    "取件码",
    "驿站",
    "丰巢",
    "菜鸟",
    "快递",
    "提货码",
    "核销码",
    "排号",
];

const PHONE_LABELS: &[&str] = &[
    "客服热线",
    "客服电话",
    "服务热线",
    "热线",
    "致电",
    "拨打",
    "联系电话",
    "手机号码",
    "手机号",
    "电话",
    "联系方式",
    "call us",
    "hotline",
    "support line",
    "support phone",
    "phone number",
    "phone",
    "contact us",
    "tel",
    "telephone",
];

const HOTLINES: &[&str] = &[
    "10086", "10010", "10000", "95555", "95588", "95533", "95559", "95566", "95599", "95338",
];

const CARD_TAIL_LABELS: &[&str] = &[
    "尾号",
    "末四位",
    "末4位",
    "卡号后四位",
    "后四位",
    "后4位",
    "ending in",
    "ending with",
    "last 4 digits",
    "last four digits",
    "last 4",
    "last four",
];

const ORDER_LABELS: &[&str] = &[
    "订单号",
    "订单编号",
    "运单号",
    "快递单号",
    "物流单号",
    "交易流水号",
    "流水号",
    "参考号",
    "交易号",
    "订单",
    "运单",
    "order number",
    "order no",
    "order id",
    "order #",
    "order",
    "tracking number",
    "tracking",
    "waybill",
    "shipment number",
    "invoice number",
    "invoice #",
    "reference number",
    "transaction id",
    "txn id",
];

const MONEY_LABELS: &[&str] = &[
    "消费", "金额", "扣款", "余额", "价格", "售价", "原价", "优惠", "折扣", "返现", "红包", "积分",
    "转账", "收入", "支出", "账单", "工资", "还款", "借款", "贷款", "到账", "满", "减", "amount",
    "total", "price", "balance", "charge", "charged", "paid", "usd", "cny", "rmb", "eur", "gbp",
    "jpy",
];

const MONEY_AFTER_UNITS: &[&str] = &[
    "元",
    "圆",
    "块",
    "万元",
    "美元",
    "港元",
    "欧元",
    "日元",
    "积分",
    "金币",
    "里程",
    "人民币",
    "usd",
    "cny",
    "rmb",
    "eur",
    "gbp",
    "jpy",
];

const DURATION_UNITS: &[&str] = &[
    "分钟", "秒钟", "秒", "小时", "天", "日", "个月", "minutes", "minute", "mins", "min",
    "seconds", "second", "secs", "hours", "hour", "hrs", "days", "day", "weeks", "week",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CandidateKind {
    Continuous,
    Grouped,
    Prefixed,
    Alphanumeric,
}

#[derive(Debug, Clone)]
struct Candidate {
    start: usize,
    end: usize,
    code: String,
    kind: CandidateKind,
}

#[derive(Debug, Clone, Copy)]
struct KeywordHit {
    start: usize,
    end: usize,
    strength: KeywordStrength,
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn find_keyword_hits(text: &str) -> Vec<KeywordHit> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut hits = Vec::new();
    for keyword in KEYWORDS {
        for (start, _) in lower.match_indices(keyword.text) {
            let end = start + keyword.text.len();
            if keyword.ascii {
                let first = keyword.text.as_bytes()[0];
                let last = keyword.text.as_bytes()[keyword.text.len() - 1];
                if first.is_ascii_alphanumeric() && start > 0 && is_word_byte(bytes[start - 1]) {
                    continue;
                }
                if last.is_ascii_alphanumeric() && end < bytes.len() && is_word_byte(bytes[end]) {
                    continue;
                }
            }
            hits.push(KeywordHit {
                start,
                end,
                strength: keyword.strength,
            });
        }
    }
    hits
}

fn find_candidates(text: &str) -> Vec<Candidate> {
    let bytes = text.as_bytes();
    let mut candidates = Vec::new();
    collect_numeric_candidates(text, bytes, &mut candidates);
    collect_alphanumeric_candidates(text, bytes, &mut candidates);
    candidates
}

fn collect_numeric_candidates(text: &str, bytes: &[u8], out: &mut Vec<Candidate>) {
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        if !bytes[i].is_ascii_digit() || (i > 0 && is_word_byte(bytes[i - 1])) {
            i += 1;
            continue;
        }

        let mut groups: Vec<(usize, usize)> = Vec::new();
        let mut cursor = i;
        loop {
            let group_start = cursor;
            while cursor < len && bytes[cursor].is_ascii_digit() {
                cursor += 1;
            }
            groups.push((group_start, cursor));
            if cursor < len && (bytes[cursor] == b'-' || bytes[cursor] == b' ') {
                let next = cursor + 1;
                if next < len && bytes[next].is_ascii_digit() {
                    cursor = next;
                    continue;
                }
            }
            break;
        }
        let chain_end = cursor;
        let after_boundary = chain_end == len || !is_word_byte(bytes[chain_end]);
        if after_boundary {
            if groups.len() == 1 {
                let (group_start, group_end) = groups[0];
                let digits = group_end - group_start;
                if (4..=8).contains(&digits) {
                    if group_start >= 2
                        && bytes[group_start - 1] == b'-'
                        && bytes[group_start - 2].is_ascii_uppercase()
                        && (group_start - 2 == 0 || !is_word_byte(bytes[group_start - 3]))
                    {
                        out.push(Candidate {
                            start: group_start - 2,
                            end: group_end,
                            code: text[group_start..group_end].to_string(),
                            kind: CandidateKind::Prefixed,
                        });
                    } else {
                        out.push(Candidate {
                            start: group_start,
                            end: group_end,
                            code: text[group_start..group_end].to_string(),
                            kind: CandidateKind::Continuous,
                        });
                    }
                }
            } else if groups.len() == 2 {
                let total: usize = groups.iter().map(|(a, b)| b - a).sum();
                let first_len = groups[0].1 - groups[0].0;
                let second_len = groups[1].1 - groups[1].0;
                if (4..=8).contains(&total) && !is_date_like_numeric_group(first_len, second_len) {
                    let start = groups[0].0;
                    let end = groups[1].1;
                    let mut code = String::with_capacity(total);
                    for (group_start, group_end) in &groups {
                        code.push_str(&text[*group_start..*group_end]);
                    }
                    out.push(Candidate {
                        start,
                        end,
                        code,
                        kind: CandidateKind::Grouped,
                    });
                }
            }
        }
        i = chain_end;
    }
}

// A two-group numeric token shaped like a date is never an OTP group:
// 12-23 (month-day), 2026-12 (year-month), 12-2026, or 2026-1. Typical
// grouped codes (123-456, 123 456, 1234 5678) keep their shape.
fn is_date_like_numeric_group(first: usize, second: usize) -> bool {
    (first == 2 && second == 2)
        || (first == 4 && (1..=2).contains(&second))
        || ((1..=2).contains(&first) && second == 4)
}

fn collect_alphanumeric_candidates(text: &str, bytes: &[u8], out: &mut Vec<Candidate>) {
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        if !bytes[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let start = i;
        while i < len && bytes[i].is_ascii_alphanumeric() {
            i += 1;
        }
        if i - start != 6 {
            continue;
        }
        let token = &bytes[start..i];
        let has_digit = token.iter().any(u8::is_ascii_digit);
        let has_upper = token.iter().any(u8::is_ascii_uppercase);
        let has_alpha = token.iter().any(u8::is_ascii_alphabetic);
        if has_digit && has_upper && has_alpha {
            out.push(Candidate {
                start,
                end: i,
                code: text[start..i].to_string(),
                kind: CandidateKind::Alphanumeric,
            });
        }
    }
}

fn trim_char_boundary_backward(text: &str, mut index: usize) -> usize {
    if index > text.len() {
        index = text.len();
    }
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn trim_char_boundary_forward(text: &str, mut index: usize) -> usize {
    if index > text.len() {
        index = text.len();
    }
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

fn preceding(text: &str, end: usize, max_bytes: usize) -> &str {
    let start = trim_char_boundary_backward(text, end.saturating_sub(max_bytes));
    &text[start..end]
}

fn following(text: &str, start: usize, max_bytes: usize) -> &str {
    let end = trim_char_boundary_forward(text, start.saturating_add(max_bytes).min(text.len()));
    &text[start..end]
}

fn trim_label_tail(mut tail: &str) -> &str {
    loop {
        let old = tail;
        tail = tail.trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, ':' | '：' | '=' | '，' | ',' | '（' | '(' | '#')
        });
        if let Some(stripped) = tail.strip_suffix('为').or_else(|| tail.strip_suffix('是')) {
            tail = stripped;
        }
        if let Some(stripped) = tail.strip_suffix(" is") {
            tail = stripped;
        }
        if tail == old {
            break;
        }
    }
    tail
}

fn label_just_before(before: &str, labels: &[&str]) -> bool {
    let lower = before.to_ascii_lowercase();
    let tail = trim_label_tail(&lower);
    labels.iter().any(|label| tail.ends_with(label))
}

fn label_after(after: &str, labels: &[&str]) -> bool {
    let lower = after.to_ascii_lowercase();
    let mut head = lower.trim_start();
    if let Some(stripped) = head.strip_prefix('为').or_else(|| head.strip_prefix('是')) {
        head = stripped.trim_start();
    }
    if let Some(stripped) = head.strip_prefix("is ") {
        head = stripped.trim_start();
    }
    labels.iter().any(|label| head.starts_with(label))
}

fn starts_date_suffix(text: &str) -> bool {
    let bytes = text.as_bytes();
    let Some(&separator) = bytes.first() else {
        return false;
    };
    if separator != b'-' && separator != b'/' {
        return false;
    }
    let rest = &bytes[1..];
    let mut first = 0usize;
    while first < rest.len() && rest[first].is_ascii_digit() && first < 2 {
        first += 1;
    }
    if first == 0 || first > 2 || rest.get(first) != Some(&separator) {
        return false;
    }
    let mut second = first + 1;
    let mut digits = 0usize;
    while second < rest.len() && rest[second].is_ascii_digit() && digits < 2 {
        second += 1;
        digits += 1;
    }
    digits > 0
}

fn candidate_inside_url(text: &str, start: usize, end: usize) -> bool {
    let bytes = text.as_bytes();
    let mut token_start = start;
    while token_start > 0 {
        let byte = bytes[token_start - 1];
        if !byte.is_ascii() || byte.is_ascii_whitespace() {
            break;
        }
        token_start -= 1;
    }
    let mut token_end = end;
    while token_end < bytes.len() {
        let byte = bytes[token_end];
        if !byte.is_ascii() || byte.is_ascii_whitespace() {
            break;
        }
        token_end += 1;
    }
    let token = text[token_start..token_end].to_ascii_lowercase();
    token.contains("://")
        || token.contains("www.")
        || token.contains('@')
        || (token.contains('/') && token.contains('.'))
        || token.contains(".com")
        || token.contains(".cn")
        || token.contains(".net")
        || token.contains(".org")
}

fn candidate_is_excluded(text: &str, candidate: &Candidate) -> bool {
    let before = preceding(text, candidate.start, 96);
    let after = following(text, candidate.end, 96);
    let before_trimmed = before.trim_end();
    let after_trimmed = after.trim_start();
    let after_lower = after_trimmed.to_ascii_lowercase();

    // Pickup / delivery language is a strong negative context. An adjacent
    // authentication keyword can still rescue the other number in the message.
    if label_just_before(before, PICKUP_LABELS) || label_after(after_trimmed, PICKUP_LABELS) {
        return true;
    }

    if candidate_inside_url(text, candidate.start, candidate.end) {
        return true;
    }

    if after_trimmed.starts_with('%')
        || after_trimmed.starts_with('％')
        || before_trimmed.ends_with("百分之")
        || before_trimmed.ends_with("百分比")
    {
        return true;
    }

    // Decimal numbers (money, measurements, version/date fragments).
    if after_trimmed.starts_with('.')
        && after_trimmed
            .as_bytes()
            .get(1)
            .is_some_and(u8::is_ascii_digit)
    {
        return true;
    }
    if let Some(stripped) = before_trimmed.strip_suffix('.') {
        if stripped.as_bytes().last().is_some_and(u8::is_ascii_digit) {
            return true;
        }
    }

    // Dates, years, and clock-like fragments.
    if after_trimmed.starts_with('年')
        || after_trimmed.starts_with('月')
        || after_trimmed.starts_with('日')
        || after_trimmed.starts_with('号')
        || before_trimmed.ends_with('年')
        || before_trimmed.ends_with('月')
        || before_trimmed.ends_with('日')
        || starts_date_suffix(after_trimmed)
    {
        return true;
    }

    if DURATION_UNITS
        .iter()
        .any(|unit| after_lower.starts_with(unit))
    {
        return true;
    }

    // Money: a unit right after, a currency symbol right before, or a clear
    // amount label immediately before the number.
    if MONEY_AFTER_UNITS
        .iter()
        .any(|unit| after_lower.starts_with(unit))
        || before_trimmed.ends_with('¥')
        || before_trimmed.ends_with('￥')
        || before_trimmed.ends_with('$')
        || before_trimmed.ends_with('€')
        || before_trimmed.ends_with('£')
        || label_just_before(before, MONEY_LABELS)
    {
        return true;
    }

    if label_just_before(before, CARD_TAIL_LABELS) {
        return true;
    }

    // Hotline, customer-service phone, or masked phone tails.
    if HOTLINES.contains(&candidate.code.as_str()) {
        return true;
    }
    if label_just_before(before, PHONE_LABELS) {
        return true;
    }
    let masked_before = preceding(text, candidate.start, 24);
    if masked_before.contains('*') || masked_before.contains('•') || after_trimmed.starts_with('*')
    {
        return true;
    }

    // Order / waybill / invoice / transaction identifiers.
    if label_just_before(before, ORDER_LABELS) || label_after(after_trimmed, ORDER_LABELS) {
        return true;
    }

    false
}

fn proximity_bonus(gap: usize) -> i32 {
    if gap <= 1 {
        34
    } else if gap <= 3 {
        30
    } else if gap <= 6 {
        26
    } else if gap <= 10 {
        22
    } else if gap <= 16 {
        18
    } else if gap <= 24 {
        14
    } else if gap <= 36 {
        9
    } else if gap <= 48 {
        5
    } else {
        2
    }
}

fn base_score(candidate: &Candidate) -> i32 {
    let digits = candidate.code.len();
    let numeric_prior = match digits {
        4 => 20,
        5 => 16,
        6 => 38,
        7 => 12,
        8 => 16,
        _ => 0,
    };
    match candidate.kind {
        CandidateKind::Continuous => numeric_prior,
        CandidateKind::Grouped => numeric_prior + if digits == 6 { 4 } else { 0 },
        CandidateKind::Prefixed => numeric_prior + 8,
        CandidateKind::Alphanumeric => 18,
    }
}

fn best_keyword_hit(
    hits: &[KeywordHit],
    candidate: &Candidate,
    sms_only: bool,
    pickup_context: bool,
) -> Option<(KeywordHit, i32)> {
    let mut best: Option<(KeywordHit, i32)> = None;
    for hit in hits {
        if hit.strength == WEAK && (!sms_only || pickup_context) {
            continue;
        }
        if pickup_context && hit.strength != STRONG {
            continue;
        }
        if candidate.kind == CandidateKind::Alphanumeric && hit.strength != STRONG {
            continue;
        }
        let gap = if candidate.start >= hit.end {
            candidate.start - hit.end
        } else if hit.start >= candidate.end {
            hit.start - candidate.end
        } else {
            0
        };
        let window = if candidate.kind == CandidateKind::Alphanumeric {
            32
        } else {
            match hit.strength {
                STRONG => 64,
                MEDIUM => 48,
                WEAK => 32,
            }
        };
        if gap > window {
            continue;
        }
        let strength_score = match hit.strength {
            STRONG => 30,
            MEDIUM => 16,
            WEAK => 4,
        };
        let score = strength_score + proximity_bonus(gap);
        if best
            .as_ref()
            .is_none_or(|(_, best_score)| score > *best_score)
        {
            best = Some((*hit, score));
        }
    }
    best
}

fn lead_bonus(text: &str, candidate: &Candidate, hit: &KeywordHit) -> i32 {
    let before = preceding(text, candidate.start, 24);
    let before_lower = before.trim_end().to_ascii_lowercase();
    let mut bonus = 0;
    if before_lower.ends_with(':')
        || before_lower.ends_with('：')
        || before_lower.ends_with('=')
        || before_lower.ends_with('是')
        || before_lower.ends_with('为')
        || before_lower.ends_with(" is")
    {
        bonus += 16;
    }

    if hit.end <= candidate.start {
        let between = &text[hit.end..candidate.start];
        if between.chars().count() <= 12
            && (between.contains(':')
                || between.contains('：')
                || between.contains('=')
                || between.contains('是')
                || between.contains('为'))
        {
            bonus += 10;
        }
    } else if candidate.end <= hit.start {
        let between = text[candidate.end..hit.start].to_ascii_lowercase();
        let trimmed = between.trim();
        if trimmed.starts_with("is ")
            || trimmed.starts_with("are ")
            || trimmed.starts_with("as ")
            || trimmed.starts_with("is:")
            || trimmed.starts_with("is your")
        {
            bonus += 12;
        }
    }
    bonus.min(24)
}

fn source_bonus(
    candidate: &Candidate,
    title_len: usize,
    subtitle_start: usize,
    message_start: usize,
) -> i32 {
    if candidate.start >= message_start {
        4
    } else if candidate.start >= subtitle_start {
        2
    } else if candidate.end <= title_len {
        0
    } else {
        2
    }
}

fn is_numeric_only(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty()
        && trimmed
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '-' | '+' | '(' | ')' | '.'))
}

fn valid_signature(inner: &str) -> bool {
    let trimmed = inner.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 24 {
        return false;
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return false;
    }
    if !trimmed
        .chars()
        .any(|c| c.is_ascii_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(&c))
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !matches!(
        lower.as_str(),
        "verify"
            | "verification"
            | "verification code"
            | "security code"
            | "otp"
            | "code"
            | "验证码"
            | "验证"
            | "短信"
            | "login"
            | "sign in"
            | "click here"
            | "here"
            | "link"
    )
}

fn signature_in(value: &str) -> Option<(usize, String)> {
    let mut found: Option<(usize, String)> = None;
    for (open, close) in [('【', '】'), ('[', ']')] {
        let Some(start) = value.find(open) else {
            continue;
        };
        let content_start = start + open.len_utf8();
        let Some(relative_end) = value[content_start..].find(close) else {
            continue;
        };
        let inner = &value[content_start..content_start + relative_end];
        if !valid_signature(inner) {
            continue;
        }
        let signature = format!("{open}{}{close}", inner.trim());
        if found
            .as_ref()
            .is_none_or(|(found_start, _)| start < *found_start)
        {
            found = Some((start, signature));
        }
    }
    found.map(|(_, signature)| (0, signature))
}

fn sanitize_display(value: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let cleaned: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let mut out: String = collapsed.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

fn short_app_name(app_id: &str) -> String {
    let short = app_id
        .rsplit('.')
        .next()
        .filter(|part| !part.is_empty())
        .unwrap_or(app_id);
    sanitize_display(short, 32)
}

fn sender_for(notification: &AncsNotification) -> String {
    // An SMS signature in the body is a better sender than a phone number or
    // contact title. Prefer the message, then title, then subtitle.
    for field in [
        &notification.message,
        &notification.title,
        &notification.subtitle,
    ] {
        if let Some((_, signature)) = signature_in(field) {
            return sanitize_display(&signature, 32);
        }
    }
    let title = sanitize_display(&notification.title, 32);
    if !title.is_empty() {
        return title;
    }
    let short = short_app_name(&notification.app_id);
    if !short.is_empty() {
        return short;
    }
    "iPhone".to_string()
}

fn padded_sender(sender: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    if sender.chars().count() <= max_chars {
        return sender.to_string();
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let mut out: String = sender.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

/// Extracts one verification code from an ANCS notification.
///
/// When sms_only is true only com.apple.MobileSMS is considered. When false,
/// other apps are allowed but weak prompts such as "code is" and "code:" are
/// ignored, so a strong verification/security keyword is required.
pub fn extract_otp(notification: &AncsNotification, sms_only: bool) -> Option<OtpMatch> {
    if sms_only && notification.app_id != SMS_APP_ID {
        return None;
    }

    let text = format!(
        "{}\n{}\n{}",
        notification.title, notification.subtitle, notification.message
    );
    let hits = find_keyword_hits(&text);
    if hits.is_empty() {
        return None;
    }
    let pickup_context = {
        let lower = text.to_ascii_lowercase();
        PICKUP_TERMS.iter().any(|term| lower.contains(term))
    };
    let numeric_sms_title =
        notification.app_id == SMS_APP_ID && is_numeric_only(&notification.title);

    let title_len = notification.title.len();
    let subtitle_start = title_len + 1;
    let message_start = subtitle_start + notification.subtitle.len() + 1;
    let sender = sender_for(notification);

    let mut best: Option<(i32, OtpMatch)> = None;
    for candidate in find_candidates(&text) {
        if numeric_sms_title && candidate.end <= title_len {
            continue;
        }
        if candidate_is_excluded(&text, &candidate) {
            continue;
        }
        let Some((hit, keyword_score)) =
            best_keyword_hit(&hits, &candidate, sms_only, pickup_context)
        else {
            continue;
        };
        let score = base_score(&candidate)
            + keyword_score
            + lead_bonus(&text, &candidate, &hit)
            + source_bonus(&candidate, title_len, subtitle_start, message_start);
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((
                score,
                OtpMatch {
                    code: candidate.code.clone(),
                    sender: sender.clone(),
                    app_id: notification.app_id.clone(),
                },
            ));
        }
    }
    best.map(|(_, matched)| matched)
}

/// Formats the primary status-bar capsule using the Neko Island contract.
///
/// Both forms keep the full code, fit within 80 characters, and only mention
/// "已复制" when the clipboard write actually succeeded.
pub fn format_otp_bar(lang: crate::ui::Language, code: &str, copied: bool, sender: &str) -> String {
    const LIMIT: usize = 80;
    let label = lang.text("验证码", "Code");
    let prefix = if copied {
        let status = lang.text("已复制", "Copied");
        format!("{label} {code} · {status} · ")
    } else {
        format!("{label} {code} · ")
    };
    let sender = sanitize_display(sender, 80);
    let mut out = prefix;
    if sender.is_empty() {
        return out.trim_end().trim_end_matches('·').trim_end().to_string();
    }
    let used = out.chars().count();
    if used >= LIMIT {
        return out.chars().take(LIMIT).collect();
    }
    let remaining = LIMIT - used;
    out.push_str(&padded_sender(&sender, remaining));
    out
}

/// Pure in-memory 60-second deduplication keyed by (code, sender).
#[derive(Debug, Default)]
pub struct OtpDeduplicator {
    recent: HashMap<(String, String), Instant>,
}

impl OtpDeduplicator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns true only for a new pair in the last DEDUP_WINDOW.
    pub fn allow(&mut self, code: &str, sender: &str, now: Instant) -> bool {
        self.recent
            .retain(|_, seen| now.saturating_duration_since(*seen) < DEDUP_WINDOW);
        let key = (code.to_string(), sender.to_string());
        if self.recent.contains_key(&key) {
            return false;
        }
        self.recent.insert(key, now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sms(title: &str, message: &str) -> AncsNotification {
        AncsNotification {
            uid: 1,
            app_id: SMS_APP_ID.to_string(),
            title: title.to_string(),
            subtitle: String::new(),
            message: message.to_string(),
        }
    }

    fn app(app_id: &str, title: &str, message: &str) -> AncsNotification {
        AncsNotification {
            uid: 2,
            app_id: app_id.to_string(),
            title: title.to_string(),
            subtitle: String::new(),
            message: message.to_string(),
        }
    }

    fn code(notification: &AncsNotification, sms_only: bool) -> Option<String> {
        extract_otp(notification, sms_only).map(|matched| matched.code)
    }

    fn assert_sms(message: &str, expected: &str) {
        assert_eq!(
            code(&sms("银行", message), true).as_deref(),
            Some(expected),
            "message: {message}"
        );
    }

    fn assert_none_sms(message: &str) {
        assert_eq!(
            code(&sms("消息", message), true),
            None,
            "message: {message}"
        );
    }

    fn assert_none_app(notification: &AncsNotification, sms_only: bool) {
        assert_eq!(
            code(notification, sms_only),
            None,
            "message: {}",
            notification.message
        );
    }

    #[test]
    fn cmb_transaction_noise_selects_otp_over_card_tail_and_amount() {
        assert_sms(
            "【招商银行】您尾号8821的储蓄卡消费199.00元，验证码492013，5分钟内有效，切勿泄露。",
            "492013",
        );
    }

    #[test]
    fn cmb_bank_with_colon_and_signature() {
        let n = sms(
            "招商银行",
            "【招商银行】您的验证码为：492013，5分钟内有效，请勿泄露。",
        );
        let matched = extract_otp(&n, true).unwrap();
        assert_eq!(matched.code, "492013");
        assert_eq!(matched.sender, "【招商银行】");
        assert_eq!(matched.app_id, SMS_APP_ID);
    }

    #[test]
    fn icbc_dynamic_password() {
        assert_sms("【工商银行】动态密码：654321，请妥善保管。", "654321");
    }

    #[test]
    fn ccb_short_verification_code() {
        assert_sms("【建设银行】验证码：8831，5分钟内有效。", "8831");
    }

    #[test]
    fn alipay_login_code() {
        assert_sms(
            "【支付宝】登录验证码 492013，用于登录支付宝账户。",
            "492013",
        );
    }

    #[test]
    fn wechat_hyphenated_code() {
        assert_sms("【微信】登录验证码：123-456，请在5分钟内输入。", "123456");
    }

    #[test]
    fn unionpay_dynamic_passcode() {
        assert_sms("【云闪付】动态口令：123456，请勿向他人透露。", "123456");
    }

    #[test]
    fn china_mobile_login_code() {
        assert_sms("【中国移动】您的登录验证码为 8831，有效期为5分钟。", "8831");
    }

    #[test]
    fn china_telecom_sms_code() {
        assert_sms("【中国电信】短信验证码 654321，10分钟内有效。", "654321");
    }

    #[test]
    fn jd_ecommerce_code() {
        assert_sms(
            "【京东】验证码：739204，您正在进行身份验证，请勿泄露。",
            "739204",
        );
    }

    #[test]
    fn taobao_login_check_code() {
        assert_sms("【淘宝】登录校验码 482913，请勿转发给他人。", "482913");
    }

    #[test]
    fn didi_dynamic_code() {
        assert_sms("【滴滴出行】动态码为 918273，请尽快使用。", "918273");
    }

    #[test]
    fn one_time_password_chinese() {
        assert_sms("【某银行】一次性密码是 123456，请立即使用。", "123456");
    }

    #[test]
    fn chinese_security_code() {
        assert_sms("【某平台】安全码：8821，仅用于本次登录。", "8821");
    }

    #[test]
    fn chinese_confirmation_code() {
        assert_sms("【支付平台】确认码 123456，10分钟内有效。", "123456");
    }

    #[test]
    fn chinese_authentication_code() {
        assert_sms("【认证中心】认证码 654321，请勿泄露。", "654321");
    }

    #[test]
    fn chinese_sms_code_four_digits() {
        assert_sms("【服务号】短信码 4321，仅限本人使用。", "4321");
    }

    #[test]
    fn candidate_before_keyword_is_accepted() {
        assert_sms("请将 918273 作为您的登录验证码。", "918273");
    }

    #[test]
    fn lead_character_shi_before_code() {
        assert_sms("【某App】验证码是 123456。", "123456");
    }

    #[test]
    fn four_digit_code_after_keyword() {
        assert_sms("【某App】验证码 1234，请勿泄露。", "1234");
    }

    #[test]
    fn eight_digit_code_is_accepted() {
        assert_sms("【某平台】验证码：12345678，仅限本次使用。", "12345678");
    }

    #[test]
    fn seven_digit_code_is_accepted() {
        assert_sms("【某平台】验证码：1234567，请保管好。", "1234567");
    }

    #[test]
    fn spaced_code_is_normalized() {
        assert_sms("【银行】校验码 908 172，请勿泄露。", "908172");
    }

    #[test]
    fn explicit_g_prefix_is_stripped() {
        let n = app(
            "com.google.Gmail",
            "Google",
            "G-492013 is your Google verification code.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("492013"));
    }

    #[test]
    fn month_day_group_is_not_an_otp() {
        assert_none_sms("【银行】验证码已发送，12-23 前有效。");
    }

    #[test]
    fn year_month_group_is_not_an_otp() {
        assert_none_sms("您的验证码将于 2026-12 到期。");
    }

    #[test]
    fn year_month_space_group_is_not_an_otp() {
        assert_none_sms("您的验证码将于 2026 12 到期。");
    }

    #[test]
    fn four_and_four_grouped_digits_remain_valid() {
        assert_sms("【银行】校验码 1234-5678，请勿泄露。", "12345678");
    }

    #[test]
    fn dynamic_code_chinese_variant() {
        assert_sms("【某App】动态码 492013，请勿泄露。", "492013");
    }

    #[test]
    fn login_code_chinese_variant() {
        assert_sms("【某App】登录码：123456，10分钟内有效。", "123456");
    }

    #[test]
    fn one_time_password_variant() {
        assert_sms("【某App】一次性密码：654321，请立即修改密码。", "654321");
    }

    #[test]
    fn square_bracket_signature_is_preferred() {
        let n = app(
            "com.github.stp",
            "GitHub",
            "[GitHub] Your verification code is 8831.",
        );
        let matched = extract_otp(&n, false).unwrap();
        assert_eq!(matched.code, "8831");
        assert_eq!(matched.sender, "[GitHub]");
    }

    #[test]
    fn title_is_used_when_no_signature_exists() {
        let n = app(
            "com.github.stp",
            "GitHub",
            "Your verification code is 8831.",
        );
        let matched = extract_otp(&n, false).unwrap();
        assert_eq!(matched.sender, "GitHub");
    }

    #[test]
    fn app_id_short_name_is_the_last_sender_fallback() {
        let n = app("com.example.Auth", "", "Your verification code is 8831.");
        let matched = extract_otp(&n, false).unwrap();
        assert_eq!(matched.sender, "Auth");
    }

    #[test]
    fn mixed_alphanumeric_code_requires_strong_keyword() {
        let n = app(
            "com.example.authenticator",
            "Secure",
            "Your security code is A1B2C3.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("A1B2C3"));
    }

    #[test]
    fn mixed_alphanumeric_code_can_contain_lowercase_letters() {
        let n = app(
            "com.example.authenticator",
            "Secure",
            "Your verification code is Ab12Cd.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("Ab12Cd"));
    }

    #[test]
    fn apple_id_english_notification() {
        let n = app(
            "com.apple.account.notifications",
            "Apple",
            "Your Apple ID verification code is: 482913.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("482913"));
    }

    #[test]
    fn google_english_notification() {
        let n = app(
            "com.google.Gmail",
            "Google",
            "Your Google verification code is 492013.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("492013"));
    }

    #[test]
    fn github_english_notification() {
        let n = app(
            "com.github.stp",
            "GitHub",
            "Your verification code is 8831.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("8831"));
    }

    #[test]
    fn aws_authentication_code_notification() {
        let n = app(
            "com.amazon.aws",
            "AWS",
            "Authentication code: 654321. Do not share it.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("654321"));
    }

    #[test]
    fn discord_english_notification() {
        let n = app(
            "com.discord",
            "Discord",
            "Your verification code is 492013.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("492013"));
    }

    #[test]
    fn microsoft_security_code_notification() {
        let n = app(
            "com.microsoft.authenticator",
            "Microsoft",
            "Your security code is 1234.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("1234"));
    }

    #[test]
    fn english_code_before_keyword() {
        let n = app(
            "com.example.login",
            "Example",
            "Use 8831 as your verification code.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("8831"));
    }

    #[test]
    fn english_passcode() {
        let n = app(
            "com.apple.Passwords",
            "Passwords",
            "Your passcode is 482913.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("482913"));
    }

    #[test]
    fn english_2fa() {
        let n = app("com.example.login", "Example", "Your 2FA code is 8831.");
        assert_eq!(code(&n, false).as_deref(), Some("8831"));
    }

    #[test]
    fn english_otp() {
        let n = app("com.example.login", "Example", "Your OTP is 123456.");
        assert_eq!(code(&n, false).as_deref(), Some("123456"));
    }

    #[test]
    fn english_pin_code() {
        let n = app("com.example.login", "Example", "Your PIN code is 4920.");
        assert_eq!(code(&n, false).as_deref(), Some("4920"));
    }

    #[test]
    fn english_login_code() {
        let n = app("com.example.login", "Example", "Your login code is 492013.");
        assert_eq!(code(&n, false).as_deref(), Some("492013"));
    }

    #[test]
    fn english_confirmation_code_grouped() {
        let n = app(
            "com.example.login",
            "Example",
            "Your confirmation code is 123-456.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("123456"));
    }

    #[test]
    fn english_confirm_code() {
        let n = app(
            "com.example.login",
            "Example",
            "Your confirm code is 654321.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("654321"));
    }

    #[test]
    fn english_one_time_password() {
        let n = app(
            "com.example.login",
            "Example",
            "Your one-time password is 8821.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("8821"));
    }

    #[test]
    fn english_one_time_code() {
        let n = app(
            "com.example.login",
            "Example",
            "Your one-time code is 8831.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("8831"));
    }

    #[test]
    fn pickup_code_is_never_an_otp() {
        assert_none_sms("【丰巢】取件码 882134，请到驿站领取。");
    }

    #[test]
    fn courier_pickup_prompt_is_rejected() {
        assert_none_sms("【顺丰快递】您的快递已到，取件码为 123456。");
    }

    #[test]
    fn pickup_context_with_separate_login_code_allows_the_login_code() {
        assert_sms("【菜鸟驿站】取件码 882134，登录验证码 654321。", "654321");
    }

    #[test]
    fn pickup_context_cannot_rescue_weak_english_pickup_code() {
        let n = app("com.example.courier", "Courier", "Pickup code: 492013");
        assert_none_app(&n, false);
    }

    #[test]
    fn bank_transaction_without_code_is_rejected() {
        assert_none_sms("【招商银行】您尾号8821的储蓄卡消费199.00元，余额12345.67元。");
    }

    #[test]
    fn order_number_without_code_is_rejected() {
        assert_none_sms("【京东】您的订单号 12345678 已发货，请注意查收。");
    }

    #[test]
    fn order_number_near_verification_code_is_excluded() {
        assert_sms("【京东】订单号 654321，您的验证码为 492013。", "492013");
    }

    #[test]
    fn verification_text_cannot_make_order_id_win() {
        assert_sms("【京东】验证码 123456，订单号654321已发货。", "123456");
    }

    #[test]
    fn year_and_chinese_date_are_excluded() {
        assert_none_sms("【某平台】验证码有效期至 2026年12月23日，请重新获取。");
    }

    #[test]
    fn slash_date_is_excluded() {
        assert_none_sms("验证码 2026/12/23 前有效，请登录查看。");
    }

    #[test]
    fn hyphenated_date_is_not_split_into_otp() {
        assert_none_sms("验证码 2026-12-23 前有效，请重新获取。");
    }

    #[test]
    fn amount_does_not_beat_the_real_code() {
        assert_sms(
            "【活动】登录验证码 123456，消费满 10000 元立减 5000 元。",
            "123456",
        );
    }

    #[test]
    fn amount_only_promotion_has_no_otp() {
        assert_none_sms("【某银行】验证码活动：消费满 10000 元立减 5000 元。");
    }

    #[test]
    fn amount_without_currency_still_excluded_by_label() {
        assert_none_sms("您的验证码消息已发送，本次消费1999元。");
    }

    #[test]
    fn card_tail_and_charge_without_code_are_rejected() {
        assert_none_sms("【银行】您尾号8821的储蓄卡消费199.00元，验证码已发送。");
    }

    #[test]
    fn english_ending_in_number_is_excluded() {
        let n = app(
            "com.example.bank",
            "Bank",
            "Your verification code was sent. Card ending in 8821 was charged 199.00 USD.",
        );
        assert_none_app(&n, false);
    }

    #[test]
    fn customer_service_hotline_is_excluded() {
        assert_sms("【银行】验证码 492013，客服热线 95555。", "492013");
    }

    #[test]
    fn four_hundred_phone_is_not_an_otp() {
        assert_sms("您的验证码 492013，请勿拨打 400-800-1234 咨询。", "492013");
    }

    #[test]
    fn masked_phone_tail_is_excluded() {
        assert_none_sms("验证码已发送至 138****1234，请查收。");
    }

    #[test]
    fn url_digits_are_excluded_but_real_code_wins() {
        let n = app(
            "com.example.login",
            "Example",
            "Your verification code is 492013. Visit https://example.com/123456 for help.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("492013"));
    }

    #[test]
    fn url_only_code_is_not_extracted() {
        let n = app(
            "com.example.login",
            "Example",
            "Your verification code is at https://example.com/123456",
        );
        assert_none_app(&n, false);
    }

    #[test]
    fn percentage_is_not_an_otp() {
        assert_sms("验证码 492013，中奖概率10000%。", "492013");
    }

    #[test]
    fn validity_minutes_are_not_an_otp() {
        assert_sms("验证码 492013，有效期 10080 分钟。", "492013");
    }

    #[test]
    fn weak_english_prompt_is_rejected_for_non_sms() {
        let n = app("com.example.login", "Example", "Your code is 492013.");
        assert_none_app(&n, false);
    }

    #[test]
    fn weak_english_prompt_is_allowed_for_sms() {
        assert_sms("Your code is 492013.", "492013");
    }

    #[test]
    fn weak_colon_prompt_is_rejected_for_non_sms() {
        let n = app("com.example.login", "Example", "Code: 123456");
        assert_none_app(&n, false);
    }

    #[test]
    fn weak_keyword_cannot_unlock_mixed_alphanumeric_code() {
        assert_none_sms("Your code is A1B2C3.");
    }

    #[test]
    fn ordinary_letters_are_not_mixed_alphanumeric_code() {
        let n = app(
            "com.example.login",
            "Example",
            "Your verification code is ABCDEF.",
        );
        assert_none_app(&n, false);
    }

    #[test]
    fn sms_only_blocks_a_perfectly_valid_app_notification() {
        let n = app(
            "com.github.stp",
            "GitHub",
            "Your verification code is 8831.",
        );
        assert_eq!(code(&n, true), None);
    }

    #[test]
    fn long_waybill_numbers_do_not_hide_the_code() {
        assert_sms("验证码123456，运单号123456789012，请查收。", "123456");
    }

    #[test]
    fn non_sms_strong_keyword_is_allowed() {
        let n = app(
            "com.apple.account.notifications",
            "Apple",
            "Your Apple ID verification code is 482913.",
        );
        assert_eq!(code(&n, false).as_deref(), Some("482913"));
    }

    #[test]
    fn non_sms_pickup_prompt_is_rejected() {
        let n = app(
            "com.example.locker",
            "Locker",
            "Your parcel locker pickup code is 8821.",
        );
        assert_none_app(&n, false);
    }

    #[test]
    fn sender_signature_beats_numeric_title() {
        let n = sms("95555", "【招商银行】您的验证码是492013。");
        let matched = extract_otp(&n, true).unwrap();
        assert_eq!(matched.code, "492013");
        assert_eq!(matched.sender, "【招商银行】");
    }

    #[test]
    fn dedup_suppresses_same_code_and_sender_within_sixty_seconds() {
        let mut dedup = OtpDeduplicator::new();
        let start = Instant::now();
        assert!(dedup.allow("492013", "银行", start));
        assert!(!dedup.allow("492013", "银行", start + Duration::from_secs(59)));
    }

    #[test]
    fn dedup_expires_at_sixty_seconds() {
        let mut dedup = OtpDeduplicator::new();
        let start = Instant::now();
        assert!(dedup.allow("492013", "银行", start));
        assert!(dedup.allow("492013", "银行", start + Duration::from_secs(60)));
    }

    #[test]
    fn dedup_is_keyed_by_both_code_and_sender() {
        let mut dedup = OtpDeduplicator::new();
        let start = Instant::now();
        assert!(dedup.allow("492013", "银行", start));
        assert!(dedup.allow("492013", "另一个应用", start + Duration::from_secs(1)));
        assert!(dedup.allow("654321", "银行", start + Duration::from_secs(2)));
    }

    #[test]
    fn formatting_keeps_full_code_and_respects_eighty_characters() {
        let sender = "一个非常非常非常非常非常非常非常非常非常非常长的发送方名称";
        let copied = format_otp_bar(crate::ui::Language::Chinese, "123456", true, sender);
        assert!(copied.chars().count() <= 80);
        assert!(copied.contains("123456"));
        assert!(copied.contains("已复制"));
        let not_copied = format_otp_bar(crate::ui::Language::Chinese, "123456", false, "GitHub");
        assert_eq!(not_copied, "验证码 123456 · GitHub");
    }

    #[test]
    fn formatting_with_empty_sender_has_no_dangling_separator() {
        assert_eq!(
            format_otp_bar(crate::ui::Language::Chinese, "123456", false, ""),
            "验证码 123456"
        );
        assert_eq!(
            format_otp_bar(crate::ui::Language::Chinese, "123456", true, ""),
            "验证码 123456 · 已复制"
        );
    }
}

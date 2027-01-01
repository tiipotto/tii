//! Provides functionality for handling MIME types.

use std::cmp::Ordering;
use std::fmt::{Debug, Display, Formatter};

/// QValue is defined as a fixed point number with up to 3 digits
/// after comma. with a valid range from 0 to 1.
/// We represent this as an u16 from 0 to 1000.
#[derive(Ord, PartialOrd, Eq, PartialEq, Copy, Clone, Debug, Hash)]
#[repr(transparent)]
pub struct QValue(u16);

impl QValue {
  /// q=1.0
  pub const MAX: QValue = QValue(1000);

  /// q=0.0
  pub const MIN: QValue = QValue(0);

  /// Parses the QValue in http header representation.
  /// Note: this is without the "q=" prefix!
  /// Returns none if the value is either out of bounds or otherwise invalid.
  pub fn parse(qvalue: impl AsRef<str>) -> Option<QValue> {
    let qvalue = qvalue.as_ref();
    match qvalue.len() {
      1 => {
        if qvalue == "1" {
          return Some(QValue(1000));
        }
        if qvalue == "0" {
          return Some(QValue(0));
        }

        None
      }
      2 => None,
      3 => {
        if !qvalue.starts_with("0.") {
          if qvalue == "1.0" {
            return Some(QValue(1000));
          }
          return None;
        }

        if let Ok(value) = qvalue[2..].parse::<u16>() {
          return Some(QValue(value * 100));
        }

        None
      }
      4 => {
        if !qvalue.starts_with("0.") {
          if qvalue == "1.00" {
            return Some(QValue(1000));
          }
          return None;
        }

        if let Ok(value) = qvalue[2..].parse::<u16>() {
          return Some(QValue(value * 10));
        }

        None
      }
      5 => {
        if !qvalue.starts_with("0.") {
          if qvalue == "1.000" {
            return Some(QValue(1000));
          }
          return None;
        }

        if let Ok(value) = qvalue[2..].parse::<u16>() {
          return Some(QValue(value));
        }

        None
      }
      _ => None,
    }
  }

  /// Returns the QValue in http header representation.
  /// Note: this is without the "q=" prefix!
  pub const fn as_str(&self) -> &'static str {
    tii_procmacro::qvalue_to_strs!()
  }

  /// returns this QValue as an u16. This value always ranges from 0 to 1000.
  /// 1000 corresponds to 1.0 since q-values are fixed point numbers with up to 3 digits after comma.
  pub const fn as_u16(&self) -> u16 {
    self.0
  }

  /// Returns a QValue from the given u16. Parameters greater than 1000 are clamped to 1000.
  pub const fn from_clamped(qvalue: u16) -> QValue {
    if qvalue > 1000 {
      return QValue(1000);
    }

    QValue(qvalue)
  }
}

impl Display for QValue {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.as_str())
  }
}
impl Default for QValue {
  fn default() -> Self {
    QValue(1000)
  }
}

/// Version of MimeType that can contain "*" symbols.
#[derive(Clone, PartialEq, Debug, Eq, Hash)]
pub enum AcceptMimeType {
  /// video/* or text/* or ...
  GroupWildcard(MimeGroup),
  /// text/html or application/json or ...
  Specific(MimeType),
  /// */*
  Wildcard,
}

impl AsRef<AcceptMimeType> for AcceptMimeType {
  fn as_ref(&self) -> &AcceptMimeType {
    self
  }
}

impl AcceptMimeType {
  /// Parses an accept mime type.
  pub fn parse(value: impl AsRef<str>) -> Option<AcceptMimeType> {
    let mime = value.as_ref();
    let mime = mime.split_once(";").map(|(mime, _)| mime).unwrap_or(mime);

    if mime == "*/*" {
      return Some(AcceptMimeType::Wildcard);
    }
    match MimeType::parse(mime) {
      None => match MimeGroup::parse(mime) {
        Some(group) => {
          if &mime[group.as_str().len()..] != "/*" {
            return None;
          }

          Some(AcceptMimeType::GroupWildcard(group))
        }
        None => None,
      },
      Some(mime) => Some(AcceptMimeType::Specific(mime)),
    }
  }

  /// Returns true if this AcceptMimeType permits the given mime type.
  pub fn permits_specific(&self, mime_type: impl AsRef<MimeType>) -> bool {
    match self {
      AcceptMimeType::GroupWildcard(group) => group == mime_type.as_ref().mime_group(),
      AcceptMimeType::Specific(mime) => mime == mime_type.as_ref(),
      AcceptMimeType::Wildcard => true,
    }
  }

  /// Returns true if this AcceptMimeType accepts ANY mime from the given group.
  pub fn permits_group(&self, mime_group: impl AsRef<MimeGroup>) -> bool {
    match self {
      AcceptMimeType::GroupWildcard(group) => group == mime_group.as_ref(),
      AcceptMimeType::Specific(_) => false,
      AcceptMimeType::Wildcard => true,
    }
  }

  /// Returns true if this AcceptMimeType permits ANY mime type permitted by the other AcceptMimeType.
  pub fn permits(&self, mime_type: impl AsRef<AcceptMimeType>) -> bool {
    match mime_type.as_ref() {
      AcceptMimeType::GroupWildcard(group) => self.permits_group(group),
      AcceptMimeType::Specific(mime) => self.permits_specific(mime),
      AcceptMimeType::Wildcard => matches!(self, AcceptMimeType::Wildcard),
    }
  }
}

impl Display for AcceptMimeType {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self {
      AcceptMimeType::GroupWildcard(group) => {
        f.write_str(group.as_str())?;
        f.write_str("/*")?;
      }
      AcceptMimeType::Specific(mime) => {
        f.write_str(mime.as_str())?;
      }
      AcceptMimeType::Wildcard => f.write_str("*/*")?,
    }

    Ok(())
  }
}

/// AcceptMimeType with a charset.
#[derive(Clone, PartialEq, Debug, Eq, Hash)]
pub struct AcceptMimeTypeWithCharset {
  mime: AcceptMimeType,
  charset: MimeCharset,
}

impl AcceptMimeTypeWithCharset {
  /// Constructor
  pub const fn new(mime: AcceptMimeType, charset: MimeCharset) -> Self {
    Self { mime, charset }
  }

  /// The underlying mime type
  pub const fn mime(&self) -> &AcceptMimeType {
    &self.mime
  }

  /// The underlying charset
  pub const fn charset(&self) -> &MimeCharset {
    &self.charset
  }

  /// Does this have a charset?
  pub const fn has_charset(&self) -> bool {
    !matches!(self.charset, MimeCharset::Unspecified)
  }
}
impl<T> From<T> for AcceptMimeTypeWithCharset
where
  T: Into<AcceptMimeType>,
{
  fn from(value: T) -> Self {
    AcceptMimeTypeWithCharset::new(value.into(), MimeCharset::Unspecified)
  }
}

impl<T, Y> From<(T, Y)> for AcceptMimeTypeWithCharset
where
  T: Into<AcceptMimeType>,
  Y: Into<MimeCharset>,
{
  fn from(value: (T, Y)) -> Self {
    AcceptMimeTypeWithCharset::new(value.0.into(), value.1.into())
  }
}

///
/// Represents one part of a mime string as passed in the Accept Header.
/// It's basically a combination of mime, charset, and quality value.
///
/// If no charset is specified, then `MimeCharset::Unspecified` is set.
/// If no quality is specified, then `QValue::default()` is used which corresponds to 1.0.
///
/// # See
/// <https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Accept>
#[derive(Clone, PartialEq, Debug, Eq)]
pub struct AcceptQualityMimeType {
  value: AcceptMimeType,
  charset: MimeCharset,
  q: QValue,
}

impl PartialOrd<Self> for AcceptQualityMimeType {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

impl Ord for AcceptQualityMimeType {
  fn cmp(&self, other: &Self) -> Ordering {
    other.q.cmp(&self.q)
  }
}

impl AcceptQualityMimeType {
  /// This fn parses an Accept header value from a client http request.
  /// The returned Vec is sorted in descending order of quality value q.
  pub fn parse(value: impl AsRef<str>) -> Option<Vec<Self>> {
    let mut stack_buffer = [0u8; 8];
    let value = value.as_ref();
    let mut data = Vec::new();
    for mut accept_mime in value.split(",") {
      accept_mime = accept_mime.trim();
      let mut iter = accept_mime.split(";");
      let mime = iter.next()?;
      let mut q = None;
      let mut charset = None;
      for raw_part in iter.map(str::trim) {
        if raw_part.starts_with("q=") || raw_part.starts_with("Q=") {
          if q.is_some() {
            // Multiple q
            return None;
          }
          q = Some(QValue::parse(raw_part.get(2..)?)?);
          continue;
        }

        if crate::util::ascii_to_lower_first_n(&mut stack_buffer, raw_part).starts_with("charset=")
        {
          if charset.is_some() {
            // Multiple charset
            return None;
          }
          charset = Some(MimeCharset::parse(raw_part.get(8..)?)?);
          continue;
        }

        //We don't support other attributes like level notation yet.
        return None;
      }

      let q = q.unwrap_or_default();
      let charset = charset.unwrap_or_default();

      if mime == "*/*" {
        data.push(AcceptQualityMimeType { value: AcceptMimeType::Wildcard, q, charset });
        continue;
      }

      match MimeType::parse(mime) {
        None => {
          let group = MimeGroup::parse(mime)?;
          if &mime[group.as_str().len()..] != "/*" {
            return None;
          }
          data.push(AcceptQualityMimeType {
            value: AcceptMimeType::GroupWildcard(group),
            q,
            charset,
          })
        }
        Some(mime) => {
          data.push(AcceptQualityMimeType { value: AcceptMimeType::Specific(mime), q, charset })
        }
      };
    }
    data.sort();
    Some(data)
  }

  /// Serializes a Vec of AcceptMime's into a full http header string.
  /// The returned string is guaranteed to work with the `parse` fn.
  pub fn elements_to_header_value(elements: &Vec<Self>) -> String {
    let mut buffer = String::new();
    for element in elements {
      if !buffer.is_empty() {
        buffer += ",";
      }
      buffer += element.to_string().as_str();
    }

    buffer
  }

  /// Gets the accept mime type without Q Value.
  pub fn get_type(&self) -> &AcceptMimeType {
    &self.value
  }

  /// Get the QValue of this accept mime.
  pub const fn qvalue(&self) -> QValue {
    self.q
  }

  /// Get the charset of this accept mime.
  pub const fn charset(&self) -> &MimeCharset {
    &self.charset
  }

  /// Is this a */* accept?
  pub const fn is_wildcard(&self) -> bool {
    matches!(self.value, AcceptMimeType::Wildcard)
  }

  /// Is this a group wildcard? i.e: `video/*` or `text/*`
  pub const fn is_group_wildcard(&self) -> bool {
    matches!(self.value, AcceptMimeType::GroupWildcard(_))
  }

  /// Is this a non wildcard mime? i.e: `video/mp4`
  pub const fn is_specific(&self) -> bool {
    matches!(self.value, AcceptMimeType::Specific(_))
  }

  /// Get the mime type. returns none if this is any type of wildcard mime
  pub const fn mime(&self) -> Option<&MimeType> {
    match &self.value {
      AcceptMimeType::Specific(mime) => Some(mime),
      _ => None,
    }
  }

  /// Get the mime type. returns none if this is the `*/*` mime.
  pub const fn group(&self) -> Option<&MimeGroup> {
    match &self.value {
      AcceptMimeType::Specific(mime) => Some(mime.mime_group()),
      AcceptMimeType::GroupWildcard(group) => Some(group),
      _ => None,
    }
  }

  /// Returns a AcceptMime equivalent to calling parse with `*/*`
  pub const fn wildcard(q: QValue, charset: MimeCharset) -> AcceptQualityMimeType {
    AcceptQualityMimeType { value: AcceptMimeType::Wildcard, q, charset }
  }

  /// Returns a AcceptMime equivalent to calling parse with `group/*` depending on MimeGroup.
  pub const fn from_group(
    group: MimeGroup,
    q: QValue,
    charset: MimeCharset,
  ) -> AcceptQualityMimeType {
    AcceptQualityMimeType { value: AcceptMimeType::GroupWildcard(group), q, charset }
  }

  /// Returns a AcceptMime equivalent to calling parse with `group/type` depending on MimeType.
  pub const fn from_mime(mime: MimeType, q: QValue, charset: MimeCharset) -> AcceptQualityMimeType {
    AcceptQualityMimeType { value: AcceptMimeType::Specific(mime), q, charset }
  }

  /// Returns a AcceptQualityMimeType with a specific q value and charset.
  pub const fn from_accept_mime(
    mime: AcceptMimeType,
    q: QValue,
    charset: MimeCharset,
  ) -> AcceptQualityMimeType {
    AcceptQualityMimeType { value: mime, q, charset }
  }
}

impl Default for AcceptQualityMimeType {
  fn default() -> Self {
    AcceptQualityMimeType::wildcard(QValue::default(), MimeCharset::default())
  }
}

impl Display for AcceptQualityMimeType {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(&self.value, f)?;
    if self.q.as_u16() != 1000 {
      f.write_str(";q=")?;
      f.write_str(self.q.as_str())?;
    }
    Ok(())
  }
}

/// Charset that may be included as part of an Accept-Charset header, Accept header, or Content-Type header.
#[derive(Clone, Ord, PartialOrd, Eq, PartialEq, Hash, Debug, Default)]
#[non_exhaustive]
pub enum MimeCharset {
  /// Utf-8 charset
  Utf8,
  /// ISO-88591 charset, which was widely used on the web before utf-8 became common.
  Iso88591,

  /// US-ASCII charset
  UsAscii,

  /// There is no charset information
  #[default]
  Unspecified,
  /// Other custom charset
  Other(String),
}

impl MimeCharset {
  /// Returns the string representation of the charset that is suitable for use in http headers.
  pub fn as_str(&self) -> Option<&str> {
    Some(match self {
      MimeCharset::Unspecified => return None,
      MimeCharset::Utf8 => "UTF-8",
      MimeCharset::UsAscii => "US-ASCII",
      MimeCharset::Iso88591 => "ISO-8859-1",
      MimeCharset::Other(s) => s,
    })
  }

  /// Attempt to parse http charset from the string of an http header.
  /// # Returns
  /// None if the data contains unexpected symbols.
  pub fn parse(data: impl AsRef<str>) -> Option<Self> {
    let data = data.as_ref();

    //Must be at least one longer than max match arm length!
    let mut stack_buffer = [0u8; 16];

    Some(match crate::util::ascii_to_lower_first_n(&mut stack_buffer, data) {
      "utf-8" | "utf8" => MimeCharset::Utf8,
      "iso-8859-1" => MimeCharset::Iso88591,
      "us-ascii" => MimeCharset::UsAscii,
      "" => MimeCharset::Unspecified,
      _ => {
        for c in data.chars() {
          if c.is_ascii_digit() {
            continue;
          }

          if c.is_ascii_alphabetic() {
            continue;
          }

          //https://www.iana.org/assignments/character-sets/character-sets.xhtml
          if c == '-' || c == '_' || c == '.' || c == '(' || c == ')' || c == ':' {
            continue;
          }

          return None;
        }

        MimeCharset::Other(data.to_string())
      }
    })
  }
}

/// Charset as present in the Accept-Charset http header.
#[derive(Clone, Ord, PartialOrd, Eq, PartialEq, Hash, Debug, Default)]
pub struct AcceptMimeCharset {
  charset: MimeCharset,
  q: QValue,
}

impl AcceptMimeCharset {
  /// Parses a Accept-Charset header value.
  pub fn parse(value: impl AsRef<str>) -> Option<Vec<Self>> {
    let value = value.as_ref().trim();
    if value.is_empty() {
      return Some(vec![]);
    }

    let mut data = Vec::new();
    for part in value.split(",").map(str::trim) {
      let mut iter = part.split(";");
      let charset_name = iter.next()?.trim();
      let charset = MimeCharset::parse(charset_name)?;
      let mut q = None;

      while let Some(next) = iter.next().map(str::trim) {
        if let Some(raw_q) = next.strip_prefix("q=").or_else(|| next.strip_prefix("Q=")) {
          if q.is_some() {
            // Multiple Q
            return None;
          }
          q = Some(QValue::parse(raw_q)?);
        }
      }

      let q = q.unwrap_or_default();

      data.push(AcceptMimeCharset::new(charset, q));
    }

    Some(data)
  }

  /// Constructor
  pub const fn new(charset: MimeCharset, q: QValue) -> Self {
    Self { charset, q }
  }

  /// Gets the charset
  pub const fn charset(&self) -> &MimeCharset {
    &self.charset
  }

  /// Gets the quality of the charset
  pub const fn quality(&self) -> QValue {
    self.q
  }
}

/// Mime type with charset, suitable for use in a Content-Type header.
#[derive(Clone, Ord, PartialOrd, Eq, PartialEq, Hash, Debug)]
pub struct MimeTypeWithCharset {
  mime: MimeType,
  charset: MimeCharset,
}

impl AsRef<MimeType> for MimeTypeWithCharset {
  fn as_ref(&self) -> &MimeType {
    &self.mime
  }
}

impl MimeTypeWithCharset {
  /// Constant for application/octet-stream without a charset.
  pub const APPLICATION_OCTET_STREAM: MimeTypeWithCharset =
    MimeTypeWithCharset::from_mime(MimeType::ApplicationOctetStream);

  /// Constructor
  pub const fn new(mime: MimeType, charset: MimeCharset) -> Self {
    Self { mime, charset }
  }

  /// Constructor, unspecified charset
  pub const fn from_mime(mime: MimeType) -> Self {
    Self { mime, charset: MimeCharset::Unspecified }
  }

  /// This fn parses the mime type and assumes that its in the format of a valid Content-Type header.
  pub fn parse_from_content_type_header(value: impl AsRef<str>) -> Option<Self> {
    let mut iter = value.as_ref().split(";");
    let ct = iter.next()?;
    let mt = MimeType::parse(ct.trim())?;
    let charset = loop {
      let Some(next) = iter.next().map(str::trim) else { break MimeCharset::Unspecified };

      let mut stack_buffer = [0u8; 8];
      if !crate::util::ascii_to_lower_first_n(&mut stack_buffer, next).starts_with("charset=") {
        //boundry=..... for example
        continue;
      }

      break MimeCharset::parse(next.get(8..)?)?;
    };

    Some(MimeTypeWithCharset::new(mt, charset))
  }

  /// Ref to the mime type
  pub const fn mime(&self) -> &MimeType {
    &self.mime
  }

  /// Ref to the charset
  pub const fn charset(&self) -> &MimeCharset {
    &self.charset
  }

  /// Does this have a specified charset?
  pub const fn has_charset(&self) -> bool {
    !matches!(self.charset, MimeCharset::Unspecified)
  }
}

impl Display for MimeTypeWithCharset {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    if let Some(charset) = self.charset.as_str() {
      f.write_fmt(format_args!("{}; charset={}", self.mime.as_str(), charset))
    } else {
      f.write_str(self.mime.as_str())
    }
  }
}

impl<T> From<T> for MimeTypeWithCharset
where
  T: Into<MimeType>,
{
  fn from(value: T) -> Self {
    MimeTypeWithCharset::new(value.into(), MimeCharset::Unspecified)
  }
}

impl<T, Y> From<(T, Y)> for MimeTypeWithCharset
where
  T: Into<MimeType>,
  Y: Into<MimeCharset>,
{
  fn from(value: (T, Y)) -> Self {
    MimeTypeWithCharset::new(value.0.into(), value.1.into())
  }
}

/// Mime types are split into groups denoted by whatever is before of the "/"
#[derive(Clone, Ord, PartialOrd, Eq, PartialEq, Hash, Debug)]
#[non_exhaustive]
pub enum MimeGroup {
  /// Fonts
  Font,
  /// Custom application specific things.
  Application,
  /// Images, anything that can be rendered onto a screen.
  Image,
  /// Video maybe with audio maybe without.
  Video,
  /// Audio
  Audio,
  /// Any human or pseudo human-readable text.
  Text,
  /// Anything else.
  Other(String),
}

impl AsRef<MimeGroup> for MimeGroup {
  fn as_ref(&self) -> &MimeGroup {
    self
  }
}

impl Display for MimeGroup {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.as_str())
  }
}

const WELL_KNOWN_GROUPS: &[MimeGroup] = &[
  MimeGroup::Font,
  MimeGroup::Application,
  MimeGroup::Image,
  MimeGroup::Video,
  MimeGroup::Audio,
  MimeGroup::Text,
];
impl MimeGroup {
  /// Parses a mime group from a str.
  /// This str can be either the mime group directly such as "video"
  /// or the full mime type such as "video/mp4"
  /// or the accept mime such as "video/*"
  /// both will yield Some(MimeGroup::Video)
  ///
  /// This fn returns none if the passed string contains "*" in the mime group.
  /// in the group or other invalid values.
  ///
  pub fn parse<T: AsRef<str>>(value: T) -> Option<Self> {
    let mut value = value.as_ref();
    if value.bytes().any(|b| b.is_ascii_uppercase()) {
      return Self::parse(value.to_ascii_lowercase());
    }

    if let Some((group, _)) = value.split_once("/") {
      value = group;
    }

    for char in value.bytes() {
      if !check_header_byte(char) {
        return None;
      }
    }

    Some(match value {
      "font" => MimeGroup::Font,
      "application" => MimeGroup::Application,
      "image" => MimeGroup::Image,
      "video" => MimeGroup::Video,
      "audio" => MimeGroup::Audio,
      "text" => MimeGroup::Text,
      _ => MimeGroup::Other(value.to_string()),
    })
  }

  /// returns a static array over all well known mime groups.
  #[must_use]
  pub const fn well_known() -> &'static [MimeGroup] {
    WELL_KNOWN_GROUPS
  }

  /// returns true if this is a well known http mime group.
  #[must_use]
  pub const fn is_well_known(&self) -> bool {
    !matches!(self, Self::Other(_))
  }

  /// returns true if this is a custom http mime group.
  #[must_use]
  pub const fn is_custom(&self) -> bool {
    matches!(self, Self::Other(_))
  }

  /// Returns a static str of the mime group or None if the mime type is heap allocated.
  pub const fn well_known_str(&self) -> Option<&'static str> {
    Some(match self {
      MimeGroup::Font => "font",
      MimeGroup::Application => "application",
      MimeGroup::Image => "image",
      MimeGroup::Video => "video",
      MimeGroup::Audio => "audio",
      MimeGroup::Text => "text",
      MimeGroup::Other(_) => return None,
    })
  }

  /// returns the str name of the mime group.
  /// This name can be fed back into parse to get the equivalent enum of self.
  pub fn as_str(&self) -> &str {
    match self {
      MimeGroup::Font => "font",
      MimeGroup::Application => "application",
      MimeGroup::Image => "image",
      MimeGroup::Video => "video",
      MimeGroup::Audio => "audio",
      MimeGroup::Text => "text",
      MimeGroup::Other(o) => o.as_str(),
    }
  }
}

/// Represents a MIME type as used in the `Content-Type` header.
///
/// # This list is not complete.
/// If you are missing a type then create a PR.
///
/// All PR's for types found on IANA's mime list will always be accepted.
///
/// All PR's for other types will be accepted if the file type is reasonably common
/// and the suggested mime type can found on the internet.
#[derive(Clone, Ord, PartialOrd, Eq, PartialEq, Hash, Debug)]
#[non_exhaustive]
pub enum MimeType {
  ///////////////////////////////////////// FONT
  /// font/ttf
  FontTtf,
  /// font/otf
  FontOtf,
  /// font/woff
  FontWoff,
  /// font/woff2
  FontWoff2,

  ////////////////////////////////////// Application
  /// application/x-abiword
  ApplicationAbiWord,

  /// application/x-freearc
  ApplicationFreeArc,

  /// application/vnd.amazon.ebook
  ApplicationAmazonEbook,

  /// application/x-bzip
  ApplicationBzip,

  /// application/x-bzip2
  ApplicationBzip2,

  /// application/x-cdf
  ApplicationCDAudio,

  /// application/x-csh
  ApplicationCShell,

  /// application/msword
  ApplicationMicrosoftWord,

  /// application/vnd.openxmlformats-officedocument.wordprocessingml.document
  ApplicationMicrosoftWordXml,

  /// application/vnd.ms-fontobject
  ApplicationMicrosoftFont,

  /// application/epub+zip
  ApplicationEpub,

  /// application/gzip IANA
  /// application/x-gzip Microsoft
  ApplicationGzip,

  /// application/java-archive
  ApplicationJar,

  /// application/x-java-class
  ApplicationJavaClass,

  /// application/octet-stream
  ApplicationOctetStream,
  /// application/json
  ApplicationJson,

  /// application/ld+json
  ApplicationJsonLd,

  /// application/yaml
  ApplicationYaml,

  /// application/x-lua
  TextLua,

  /// application/x-lua-bytecode
  ApplicationLuaBytecode,

  /// application/pdf
  ApplicationPdf,
  /// application/zip
  ApplicationZip,

  /// application/vnd.apple.installer+xml
  ApplicationAppleInstallerPackage,

  ///application/x-mach-binary
  ApplicationAppleMachBinary,

  /// application/vnd.oasis.opendocument.presentation
  ApplicationOpenDocumentPresentation,

  /// application/vnd.oasis.opendocument.spreadsheet
  ApplicationOpenDocumentSpreadsheet,

  /// application/vnd.oasis.opendocument.text
  ApplicationOpenDocumentText,

  /// application/ogg
  ApplicationOgg,

  /// application/x-httpd-php
  ApplicationPhp,

  /// application/vnd.ms-powerpoint
  ApplicationMicrosoftPowerpoint,

  /// application/vnd.openxmlformats-officedocument.presentationml.presentation
  ApplicationMicrosoftPowerpointXml,

  /// application/vnd.rar
  ApplicationRar,

  /// application/rtf
  ApplicationRichText,

  /// application/x-sh
  ApplicationBourneShell,

  /// application/x-tar
  ApplicationTapeArchive,

  /// application/vnd.visio
  ApplicationMicrosoftVisio,

  /// application/xhtml+xml
  ApplicationXHtml,

  /// application/vnd.ms-excel
  ApplicationMicrosoftExcel,

  /// application/vnd.openxmlformats-officedocument.spreadsheetml.sheet
  ApplicationMicrosoftExcelXml,

  /// application/x-ms-installer
  ApplicationMicrosoftInstaller,

  /// application/xml
  /// text/xml
  ApplicationXml,

  /// application/vnd.mozilla.xul+xml
  ApplicationXul,

  /// application/dicom
  ApplicationDicom,

  /// application/x-7z-compressed
  Application7Zip,

  /// application/x-xz
  ApplicationXz,

  /// application/wasm
  ApplicationWasm,

  /// application/toml
  ApplicationToml,

  /// application/x-elf
  ApplicationElf,

  /// application/x-msdownload
  ApplicationDosMZExe,

  ////////////////////////////////////// VIDEO
  /// video/mp4
  VideoMp4,
  /// video/ogg
  VideoOgg,
  /// video/webm
  VideoWebm,
  /// video/x-msvideo
  VideoAvi,

  /// video/mpeg
  VideoMpeg,

  /// video/mp2t
  VideoMpegTransportStream,

  /// audio/3gpp
  Video3gpp,

  /// audio/3gpp2
  Video3gpp2,

  ///////////////////////////////////// Image animated and not
  /// image/bmp
  ImageBmp,

  /// image/gif
  ImageGif,

  /// image/jpeg
  ImageJpeg,

  /// image/avif
  ImageAvif,

  /// image/png
  ImagePng,

  /// image/qoi
  ImageQoi,

  /// image/apng
  ImageApng,

  /// image/webp
  ImageWebp,
  /// image/svg+xml
  ImageSvg,
  /// image/vnd.microsoft.icon
  ImageIcon,

  /// image/tiff
  ImageTiff,

  /// image/heic
  ImageHeic,

  ///////////////////////////////////// AUDIO
  /// audio/aac
  AudioAac,

  /// audio/midi
  /// audio/x-midi
  AudioMidi,

  /// audio/mpeg
  AudioMpeg,

  /// audio/ogg
  AudioOgg,

  /// audio/wav
  AudioWaveform,

  /// audio/webm
  AudioWebm,

  /// audio/3gpp
  Audio3gpp,

  /// audio/3gpp2
  Audio3gpp2,

  /// audio/mpeg
  AudioMp3,

  /// audio/mp4
  AudioMp4,

  //////////////////////////////////// Text documents
  /// text/css
  TextCss,
  /// text/html
  TextHtml,
  /// text/javascript
  TextJavaScript,
  /// text/rust
  TextRust,
  /// text/x-python
  TextPython,
  /// text/plain
  TextPlain,
  /// text/csv
  TextCsv,
  /// text/calendar
  TextCalendar,

  ///Anything else
  Other(MimeGroup, String),
}

impl AsRef<MimeType> for MimeType {
  fn as_ref(&self) -> &MimeType {
    self
  }
}

const WELL_KNOWN_TYPES: &[MimeType] = &[
  MimeType::FontTtf,
  MimeType::FontOtf,
  MimeType::FontWoff,
  MimeType::FontWoff2,
  MimeType::ApplicationAbiWord,
  MimeType::ApplicationFreeArc,
  MimeType::ApplicationAmazonEbook,
  MimeType::ApplicationBzip,
  MimeType::ApplicationBzip2,
  MimeType::ApplicationCDAudio,
  MimeType::ApplicationCShell,
  MimeType::ApplicationMicrosoftWord,
  MimeType::ApplicationMicrosoftWordXml,
  MimeType::ApplicationMicrosoftFont,
  MimeType::ApplicationEpub,
  MimeType::ApplicationGzip,
  MimeType::ApplicationJar,
  MimeType::ApplicationJavaClass,
  MimeType::ApplicationOctetStream,
  MimeType::ApplicationJson,
  MimeType::ApplicationJsonLd,
  MimeType::ApplicationPdf,
  MimeType::ApplicationZip,
  MimeType::ApplicationAppleInstallerPackage,
  MimeType::ApplicationAppleMachBinary,
  MimeType::ApplicationOpenDocumentPresentation,
  MimeType::ApplicationOpenDocumentSpreadsheet,
  MimeType::ApplicationOpenDocumentText,
  MimeType::ApplicationOgg,
  MimeType::ApplicationPhp,
  MimeType::ApplicationMicrosoftPowerpoint,
  MimeType::ApplicationMicrosoftPowerpointXml,
  MimeType::ApplicationRar,
  MimeType::ApplicationRichText,
  MimeType::ApplicationBourneShell,
  MimeType::ApplicationTapeArchive,
  MimeType::ApplicationMicrosoftVisio,
  MimeType::ApplicationXHtml,
  MimeType::ApplicationMicrosoftExcel,
  MimeType::ApplicationMicrosoftExcelXml,
  MimeType::ApplicationXml,
  MimeType::ApplicationXul,
  MimeType::ApplicationDicom,
  MimeType::Application7Zip,
  MimeType::ApplicationWasm,
  MimeType::ApplicationToml,
  MimeType::ApplicationElf,
  MimeType::ApplicationDosMZExe,
  MimeType::ApplicationMicrosoftInstaller,
  MimeType::VideoMp4,
  MimeType::VideoOgg,
  MimeType::VideoWebm,
  MimeType::VideoAvi,
  MimeType::VideoMpeg,
  MimeType::VideoMpegTransportStream,
  MimeType::Video3gpp,
  MimeType::Video3gpp2,
  MimeType::ImageBmp,
  MimeType::ImageGif,
  MimeType::ImageJpeg,
  MimeType::ImageAvif,
  MimeType::ImagePng,
  MimeType::ImageQoi,
  MimeType::ImageApng,
  MimeType::ImageWebp,
  MimeType::ImageSvg,
  MimeType::ImageIcon,
  MimeType::ImageTiff,
  MimeType::ImageHeic,
  MimeType::AudioAac,
  MimeType::AudioMidi,
  MimeType::AudioMpeg,
  MimeType::AudioMp3,
  MimeType::AudioOgg,
  MimeType::AudioWaveform,
  MimeType::AudioWebm,
  MimeType::Audio3gpp,
  MimeType::Audio3gpp2,
  MimeType::AudioMp4,
  MimeType::TextCss,
  MimeType::TextHtml,
  MimeType::TextJavaScript,
  MimeType::TextRust,
  MimeType::TextPython,
  MimeType::TextPlain,
  MimeType::TextCsv,
  MimeType::TextCalendar,
  MimeType::ApplicationYaml,
  MimeType::TextLua,
  MimeType::ApplicationLuaBytecode,
  MimeType::ApplicationXz,
];

impl MimeType {
  /// Associate this mime type with a given charset
  pub const fn with_charset(self, charset: MimeCharset) -> MimeTypeWithCharset {
    MimeTypeWithCharset::new(self, charset)
  }

  /// Associate this mime type the unspecified charset.
  /// The client will have to figure out the charset.
  pub const fn unspecified_charset(self) -> MimeTypeWithCharset {
    MimeTypeWithCharset::new(self, MimeCharset::Unspecified)
  }

  /// Associate this mime type with the utf-8 charset.
  pub const fn utf8(self) -> MimeTypeWithCharset {
    MimeTypeWithCharset::new(self, MimeCharset::Utf8)
  }

  /// Converts from a file extension without the `.` to the enum variant.
  /// If the MIME type cannot be inferred from the extension, returns `MimeType::ApplicationOctetStream`.
  pub fn from_extension(extension: impl AsRef<str>) -> Self {
    let mut stack_buffer = [0u8; 8];

    match crate::util::ascii_to_lower_first_n(&mut stack_buffer, extension.as_ref()) {
      "css" => MimeType::TextCss,
      "html" => MimeType::TextHtml,
      "htm" => MimeType::TextHtml,
      "js" => MimeType::TextJavaScript,
      "mjs" => MimeType::TextJavaScript,
      "rs" => MimeType::TextRust,
      "py" => MimeType::TextPython,
      "txt" => MimeType::TextPlain,
      "bmp" => MimeType::ImageBmp,
      "gif" => MimeType::ImageGif,
      "jpeg" => MimeType::ImageJpeg,
      "jpg" => MimeType::ImageJpeg,
      "png" => MimeType::ImagePng,
      "qoi" => MimeType::ImageQoi,
      "webp" => MimeType::ImageWebp,
      "svg" => MimeType::ImageSvg,
      "ico" => MimeType::ImageIcon,
      "json" => MimeType::ApplicationJson,
      "pdf" => MimeType::ApplicationPdf,
      "zip" => MimeType::ApplicationZip,
      "mp4" => MimeType::VideoMp4,
      "m4a" => MimeType::AudioMp4,
      "ogv" => MimeType::VideoOgg,
      "webm" => MimeType::VideoWebm,
      "ttf" => MimeType::FontTtf,
      "otf" => MimeType::FontOtf,
      "woff" => MimeType::FontWoff,
      "woff2" => MimeType::FontWoff2,
      "abw" => MimeType::ApplicationAbiWord,
      "arc" => MimeType::ApplicationFreeArc,
      "azw" => MimeType::ApplicationAmazonEbook,
      "bz" => MimeType::ApplicationBzip,
      "bz2" => MimeType::ApplicationBzip2,
      "cda" => MimeType::ApplicationCDAudio,
      "csh" => MimeType::ApplicationCShell,
      "doc" => MimeType::ApplicationMicrosoftWord,
      "docx" => MimeType::ApplicationMicrosoftWordXml,
      "eot" => MimeType::ApplicationMicrosoftFont,
      "epub" => MimeType::ApplicationEpub,
      "gz" => MimeType::ApplicationGzip,
      "jar" => MimeType::ApplicationJar,
      "class" => MimeType::ApplicationJavaClass,
      "bin" => MimeType::ApplicationOctetStream,
      "jsonld" => MimeType::ApplicationJsonLd,
      "mpkg" => MimeType::ApplicationAppleInstallerPackage,
      "dylib" => MimeType::ApplicationAppleMachBinary,
      "odp" => MimeType::ApplicationOpenDocumentPresentation,
      "ods" => MimeType::ApplicationOpenDocumentSpreadsheet,
      "odt" => MimeType::ApplicationOpenDocumentText,
      "ogx" => MimeType::ApplicationOgg,
      "php" => MimeType::ApplicationPhp,
      "ppt" => MimeType::ApplicationMicrosoftPowerpoint,
      "pptx" => MimeType::ApplicationMicrosoftPowerpointXml,
      "rar" => MimeType::ApplicationRar,
      "rtf" => MimeType::ApplicationRichText,
      "sh" => MimeType::ApplicationBourneShell,
      "tar" => MimeType::ApplicationTapeArchive,
      "vsd" => MimeType::ApplicationMicrosoftVisio,
      "xhtml" => MimeType::ApplicationXHtml,
      "xls" => MimeType::ApplicationMicrosoftExcel,
      "xlsx" => MimeType::ApplicationMicrosoftExcelXml,
      "xml" => MimeType::ApplicationXml,
      "xul" => MimeType::ApplicationXul,
      "dcm" => MimeType::ApplicationDicom,
      "7z" => MimeType::Application7Zip,
      "wasm" => MimeType::ApplicationWasm,
      "avi" => MimeType::VideoAvi,
      "mpeg" => MimeType::VideoMpeg,
      "ts" => MimeType::VideoMpegTransportStream,
      "3gp" => MimeType::Video3gpp,
      "3g2" => MimeType::Video3gpp2,
      "avif" => MimeType::ImageAvif,
      "apng" => MimeType::ImageApng,
      "tif" => MimeType::ImageTiff,
      "aac" => MimeType::AudioAac,
      "mid" => MimeType::AudioMidi,
      "mp2" => MimeType::AudioMpeg,
      "mpa" => MimeType::AudioMpeg,
      "mp2a" => MimeType::AudioMpeg,
      "m2a" => MimeType::AudioMpeg,
      "mp3" => MimeType::AudioMp3,
      "oga" => MimeType::AudioOgg,
      "wav" => MimeType::AudioWaveform,
      "weba" => MimeType::AudioWebm,
      "csv" => MimeType::TextCsv,
      "cal" => MimeType::TextCalendar,
      "yaml" | "yml" => MimeType::ApplicationYaml,
      "lua" => MimeType::TextLua,
      "luac" => MimeType::ApplicationLuaBytecode,
      "xz" => MimeType::ApplicationXz,
      "toml" => MimeType::ApplicationToml,
      "so" => MimeType::ApplicationElf,
      "o" => MimeType::ApplicationElf,
      "ko" => MimeType::ApplicationElf,
      "exe" => MimeType::ApplicationDosMZExe,
      "com" => MimeType::ApplicationDosMZExe,
      "dll" => MimeType::ApplicationDosMZExe,
      "sys" => MimeType::ApplicationDosMZExe,
      "heic" => MimeType::ImageHeic,
      "msi" => MimeType::ApplicationMicrosoftInstaller,
      _ => MimeType::ApplicationOctetStream,
    }
  }

  /// This function will attempt to detect the mimetype of a file based on its header bytes.
  /// Some files share the same header.
  /// In this case this function returns all known mime types with the first one being the most commonly used type that uses the given file header.
  ///
  /// It is intended to be used with files that do not have a file extension.
  /// If a file extension is available, then use `MimeType::from_file_extension`
  ///
  /// This method does not perform overly costly or deep analysis of the file header
  /// so its accuracy is limited.
  ///
  /// # Returns
  /// Empty slice if the mime type could not be detected based on header bytes.
  pub fn from_file_header(data: impl AsRef<[u8]>) -> &'static [Self] {
    crate::file_typeifier::typeify_header(data.as_ref())
  }

  /// returns the file extension that is most likely correct for the given file type.
  /// For mime types where this is not clear "bin" is returned.
  #[must_use]
  pub const fn extension(&self) -> &'static str {
    match self {
      MimeType::FontTtf => "ttf",
      MimeType::FontOtf => "otf",
      MimeType::FontWoff => "woff",
      MimeType::FontWoff2 => "woff2",
      MimeType::ApplicationAbiWord => "abw",
      MimeType::ApplicationFreeArc => "arc",
      MimeType::ApplicationAmazonEbook => "azw",
      MimeType::ApplicationBzip => "bz",
      MimeType::ApplicationBzip2 => "bz2",
      MimeType::ApplicationCDAudio => "cda",
      MimeType::ApplicationCShell => "csh",
      MimeType::ApplicationMicrosoftWord => "doc",
      MimeType::ApplicationMicrosoftWordXml => "docx",
      MimeType::ApplicationMicrosoftFont => "eot",
      MimeType::ApplicationMicrosoftInstaller => "msi",
      MimeType::ApplicationEpub => "epub",
      MimeType::ApplicationGzip => "gz",
      MimeType::ApplicationJar => "jar",
      MimeType::ApplicationJavaClass => "class",
      MimeType::ApplicationOctetStream => "bin",
      MimeType::ApplicationJson => "json",
      MimeType::ApplicationJsonLd => "jsonld",
      MimeType::ApplicationPdf => "pdf",
      MimeType::ApplicationZip => "zip",
      MimeType::ApplicationAppleInstallerPackage => "mpkg",
      MimeType::ApplicationAppleMachBinary => "dylib",
      MimeType::ApplicationOpenDocumentPresentation => "odp",
      MimeType::ApplicationOpenDocumentSpreadsheet => "ods",
      MimeType::ApplicationOpenDocumentText => "odt",
      MimeType::ApplicationOgg => "ogx",
      MimeType::ApplicationPhp => "php",
      MimeType::ApplicationMicrosoftPowerpoint => "ppt",
      MimeType::ApplicationMicrosoftPowerpointXml => "pptx",
      MimeType::ApplicationRar => "rar",
      MimeType::ApplicationRichText => "rtf",
      MimeType::ApplicationBourneShell => "sh",
      MimeType::ApplicationTapeArchive => "tar",
      MimeType::ApplicationMicrosoftVisio => "vsd",
      MimeType::ApplicationXHtml => "xhtml",
      MimeType::ApplicationMicrosoftExcel => "xls",
      MimeType::ApplicationMicrosoftExcelXml => "xlsx",
      MimeType::ApplicationXml => "xml",
      MimeType::ApplicationXul => "xul",
      MimeType::ApplicationDicom => "dcm",
      MimeType::Application7Zip => "7z",
      MimeType::ApplicationWasm => "wasm",
      MimeType::VideoMp4 => "mp4",
      MimeType::VideoOgg => "ogv",
      MimeType::VideoWebm => "webm",
      MimeType::VideoAvi => "avi",
      MimeType::VideoMpeg => "mpeg",
      MimeType::VideoMpegTransportStream => "ts",
      MimeType::Video3gpp => "3gp",
      MimeType::Video3gpp2 => "3g2",
      MimeType::ImageBmp => "bmp",
      MimeType::ImageGif => "gif",
      MimeType::ImageJpeg => "jpg",
      MimeType::ImageAvif => "avif",
      MimeType::ImagePng => "png",
      MimeType::ImageQoi => "qoi",
      MimeType::ImageApng => "apng",
      MimeType::ImageWebp => "webp",
      MimeType::ImageSvg => "svg",
      MimeType::ImageIcon => "ico",
      MimeType::ImageTiff => "tif",
      MimeType::ImageHeic => "heic",
      MimeType::AudioAac => "aac",
      MimeType::AudioMidi => "mid",
      MimeType::AudioMpeg => "mp2",
      MimeType::AudioOgg => "oga",
      MimeType::AudioWaveform => "wav",
      MimeType::AudioWebm => "weba",
      MimeType::Audio3gpp => "3gp",
      MimeType::Audio3gpp2 => "3g2",
      MimeType::AudioMp4 => "m4a",
      MimeType::AudioMp3 => "mp3",
      MimeType::TextCss => "css",
      MimeType::TextHtml => "html",
      MimeType::TextJavaScript => "js",
      MimeType::TextRust => "rs",
      MimeType::TextPython => "py",
      MimeType::TextPlain => "txt",
      MimeType::TextCsv => "csv",
      MimeType::TextCalendar => "cal",
      MimeType::ApplicationYaml => "yaml",
      MimeType::TextLua => "lua",
      MimeType::ApplicationLuaBytecode => "luac",
      MimeType::ApplicationXz => "xz",
      MimeType::Other(_, _) => "bin",
      MimeType::ApplicationToml => "toml",
      MimeType::ApplicationElf => "o",
      MimeType::ApplicationDosMZExe => "exe",
    }
  }

  /// returns the MimeGroup of this mime type.
  pub const fn mime_group(&self) -> &MimeGroup {
    match self {
      MimeType::FontTtf => &MimeGroup::Font,
      MimeType::FontOtf => &MimeGroup::Font,
      MimeType::FontWoff => &MimeGroup::Font,
      MimeType::FontWoff2 => &MimeGroup::Font,
      MimeType::ApplicationAbiWord => &MimeGroup::Application,
      MimeType::ApplicationFreeArc => &MimeGroup::Application,
      MimeType::ApplicationAmazonEbook => &MimeGroup::Application,
      MimeType::ApplicationBzip => &MimeGroup::Application,
      MimeType::ApplicationBzip2 => &MimeGroup::Application,
      MimeType::ApplicationCDAudio => &MimeGroup::Application,
      MimeType::ApplicationCShell => &MimeGroup::Application,
      MimeType::ApplicationMicrosoftWord => &MimeGroup::Application,
      MimeType::ApplicationMicrosoftWordXml => &MimeGroup::Application,
      MimeType::ApplicationMicrosoftInstaller => &MimeGroup::Application,
      MimeType::ApplicationMicrosoftFont => &MimeGroup::Application,
      MimeType::ApplicationEpub => &MimeGroup::Application,
      MimeType::ApplicationGzip => &MimeGroup::Application,
      MimeType::ApplicationJar => &MimeGroup::Application,
      MimeType::ApplicationJavaClass => &MimeGroup::Application,
      MimeType::ApplicationOctetStream => &MimeGroup::Application,
      MimeType::ApplicationJson => &MimeGroup::Application,
      MimeType::ApplicationJsonLd => &MimeGroup::Application,
      MimeType::ApplicationYaml => &MimeGroup::Application,
      MimeType::ApplicationLuaBytecode => &MimeGroup::Application,
      MimeType::ApplicationPdf => &MimeGroup::Application,
      MimeType::ApplicationZip => &MimeGroup::Application,
      MimeType::ApplicationAppleInstallerPackage => &MimeGroup::Application,
      MimeType::ApplicationAppleMachBinary => &MimeGroup::Application,
      MimeType::ApplicationOpenDocumentPresentation => &MimeGroup::Application,
      MimeType::ApplicationOpenDocumentSpreadsheet => &MimeGroup::Application,
      MimeType::ApplicationOpenDocumentText => &MimeGroup::Application,
      MimeType::ApplicationOgg => &MimeGroup::Application,
      MimeType::ApplicationPhp => &MimeGroup::Application,
      MimeType::ApplicationMicrosoftPowerpoint => &MimeGroup::Application,
      MimeType::ApplicationMicrosoftPowerpointXml => &MimeGroup::Application,
      MimeType::ApplicationRar => &MimeGroup::Application,
      MimeType::ApplicationRichText => &MimeGroup::Application,
      MimeType::ApplicationBourneShell => &MimeGroup::Application,
      MimeType::ApplicationTapeArchive => &MimeGroup::Application,
      MimeType::ApplicationMicrosoftVisio => &MimeGroup::Application,
      MimeType::ApplicationXHtml => &MimeGroup::Application,
      MimeType::ApplicationMicrosoftExcel => &MimeGroup::Application,
      MimeType::ApplicationMicrosoftExcelXml => &MimeGroup::Application,
      MimeType::ApplicationXml => &MimeGroup::Application,
      MimeType::ApplicationXul => &MimeGroup::Application,
      MimeType::ApplicationDicom => &MimeGroup::Application,
      MimeType::Application7Zip => &MimeGroup::Application,
      MimeType::ApplicationXz => &MimeGroup::Application,
      MimeType::ApplicationWasm => &MimeGroup::Application,
      MimeType::ApplicationToml => &MimeGroup::Application,
      MimeType::ApplicationElf => &MimeGroup::Application,
      MimeType::ApplicationDosMZExe => &MimeGroup::Application,
      MimeType::VideoMp4 => &MimeGroup::Video,
      MimeType::VideoOgg => &MimeGroup::Video,
      MimeType::VideoWebm => &MimeGroup::Video,
      MimeType::VideoAvi => &MimeGroup::Video,
      MimeType::VideoMpeg => &MimeGroup::Video,
      MimeType::VideoMpegTransportStream => &MimeGroup::Video,
      MimeType::Video3gpp => &MimeGroup::Video,
      MimeType::Video3gpp2 => &MimeGroup::Video,
      MimeType::ImageBmp => &MimeGroup::Image,
      MimeType::ImageGif => &MimeGroup::Image,
      MimeType::ImageJpeg => &MimeGroup::Image,
      MimeType::ImageAvif => &MimeGroup::Image,
      MimeType::ImagePng => &MimeGroup::Image,
      MimeType::ImageQoi => &MimeGroup::Image,
      MimeType::ImageApng => &MimeGroup::Image,
      MimeType::ImageWebp => &MimeGroup::Image,
      MimeType::ImageSvg => &MimeGroup::Image,
      MimeType::ImageIcon => &MimeGroup::Image,
      MimeType::ImageTiff => &MimeGroup::Image,
      MimeType::ImageHeic => &MimeGroup::Image,
      MimeType::AudioAac => &MimeGroup::Audio,
      MimeType::AudioMidi => &MimeGroup::Audio,
      MimeType::AudioMpeg => &MimeGroup::Audio,
      MimeType::AudioOgg => &MimeGroup::Audio,
      MimeType::AudioWaveform => &MimeGroup::Audio,
      MimeType::AudioWebm => &MimeGroup::Audio,
      MimeType::Audio3gpp => &MimeGroup::Audio,
      MimeType::Audio3gpp2 => &MimeGroup::Audio,
      MimeType::AudioMp4 => &MimeGroup::Audio,
      MimeType::AudioMp3 => &MimeGroup::Audio,
      MimeType::TextCss => &MimeGroup::Text,
      MimeType::TextHtml => &MimeGroup::Text,
      MimeType::TextJavaScript => &MimeGroup::Text,
      MimeType::TextRust => &MimeGroup::Text,
      MimeType::TextPython => &MimeGroup::Text,
      MimeType::TextLua => &MimeGroup::Text,
      MimeType::TextPlain => &MimeGroup::Text,
      MimeType::TextCsv => &MimeGroup::Text,
      MimeType::TextCalendar => &MimeGroup::Text,
      MimeType::Other(group, _) => group,
    }
  }

  /// Does this mime type have an extension that is only used by this mime type and not shared with any other well known mime type?
  /// Types where this returns true cannot be relied upon to work with `MimeType::from_extension`
  pub const fn has_unique_known_extension(&self) -> bool {
    match self {
      MimeType::Video3gpp2 | MimeType::Audio3gpp2 => false, //3g2 is shared
      MimeType::Video3gpp | MimeType::Audio3gpp => false,   //3gp is shared
      MimeType::AudioMp4 | MimeType::VideoMp4 | MimeType::AudioAac => false, //.mp4 can also only contain audio, aac is always in an mp4 container.
      MimeType::AudioMpeg | MimeType::VideoMpeg => false, //mpeg container can contain both audio and video with the same extension
      MimeType::Other(_, _) => false, //We don't know what the extension even is.
      _ => true,
    }
  }

  /// returns a static slice that contains all well known mime types.
  #[must_use]
  pub const fn well_known() -> &'static [MimeType] {
    WELL_KNOWN_TYPES
  }

  /// returns true if this is a well known http mime type.
  #[must_use]
  pub const fn is_well_known(&self) -> bool {
    !matches!(self, MimeType::Other(_, _))
  }

  /// returns true if this is a custom http mime type.
  #[must_use]
  pub const fn is_custom(&self) -> bool {
    matches!(self, Self::Other(_, _))
  }

  /// Returns a static str of the mime type or None if the mime type is heap allocated.
  pub const fn well_known_str(&self) -> Option<&'static str> {
    Some(match self {
      MimeType::TextCss => "text/css",
      MimeType::TextHtml => "text/html",
      MimeType::TextJavaScript => "text/javascript",
      MimeType::TextRust => "text/rust",
      MimeType::TextPython => "text/x-python",
      MimeType::TextPlain => "text/plain",
      MimeType::ImageBmp => "image/bmp",
      MimeType::ImageGif => "image/gif",
      MimeType::ImageJpeg => "image/jpeg",
      MimeType::ImagePng => "image/png",
      MimeType::ImageQoi => "image/qoi",
      MimeType::ImageWebp => "image/webp",
      MimeType::ImageSvg => "image/svg+xml",
      MimeType::ImageIcon => "image/vnd.microsoft.icon",
      MimeType::ApplicationOctetStream => "application/octet-stream",
      MimeType::ApplicationJson => "application/json",
      MimeType::ApplicationPdf => "application/pdf",
      MimeType::ApplicationZip => "application/zip",
      MimeType::VideoMp4 => "video/mp4",
      MimeType::VideoOgg => "video/ogg",
      MimeType::VideoWebm => "video/webm",
      MimeType::FontTtf => "font/ttf",
      MimeType::FontOtf => "font/otf",
      MimeType::FontWoff => "font/woff",
      MimeType::FontWoff2 => "font/woff2",
      MimeType::ApplicationAbiWord => "application/x-abiword",
      MimeType::ApplicationFreeArc => "application/x-freearc",
      MimeType::ApplicationAmazonEbook => "application/vnd.amazon.ebook",
      MimeType::ApplicationBzip => "application/x-bzip",
      MimeType::ApplicationBzip2 => "application/x-bzip2",
      MimeType::ApplicationCDAudio => "application/x-cdf",
      MimeType::ApplicationCShell => "application/x-csh",
      MimeType::ApplicationMicrosoftWord => "application/msword",
      MimeType::ApplicationMicrosoftWordXml => {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
      }
      MimeType::ApplicationMicrosoftInstaller => "application/x-ms-installer",
      MimeType::ApplicationMicrosoftFont => "application/vnd.ms-fontobject",
      MimeType::ApplicationEpub => "application/epub+zip",
      MimeType::ApplicationGzip => "application/gzip",
      MimeType::ApplicationJar => "application/java-archive",
      MimeType::ApplicationJavaClass => "application/x-java-class",
      MimeType::ApplicationJsonLd => "application/ld+json",
      MimeType::ApplicationAppleInstallerPackage => "application/vnd.apple.installer+xml",
      MimeType::ApplicationAppleMachBinary => "application/x-mach-binary",
      MimeType::ApplicationOpenDocumentPresentation => {
        "application/vnd.oasis.opendocument.presentation"
      }
      MimeType::ApplicationOpenDocumentSpreadsheet => {
        "application/vnd.oasis.opendocument.spreadsheet"
      }
      MimeType::ApplicationOpenDocumentText => "application/vnd.oasis.opendocument.text",
      MimeType::ApplicationOgg => "application/ogg",
      MimeType::ApplicationPhp => "application/x-httpd-php",
      MimeType::ApplicationMicrosoftPowerpoint => "application/vnd.ms-powerpoint",
      MimeType::ApplicationMicrosoftPowerpointXml => {
        "application/vnd.openxmlformats-officedocument.presentationml.presentation"
      }
      MimeType::ApplicationRar => "application/vnd.rar",
      MimeType::ApplicationRichText => "application/rtf",
      MimeType::ApplicationBourneShell => "application/x-sh",
      MimeType::ApplicationTapeArchive => "application/x-tar",
      MimeType::ApplicationMicrosoftVisio => "application/vnd.visio",
      MimeType::ApplicationXHtml => "application/xhtml+xml",
      MimeType::ApplicationMicrosoftExcel => "application/vnd.ms-excel",
      MimeType::ApplicationMicrosoftExcelXml => {
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
      }
      MimeType::ApplicationXml => "application/xml",
      MimeType::ApplicationXul => "application/vnd.mozilla.xul+xml",
      MimeType::ApplicationDicom => "application/dicom",
      MimeType::Application7Zip => "application/x-7z-compressed",
      MimeType::ApplicationWasm => "application/wasm",
      MimeType::ApplicationToml => "application/toml",
      MimeType::ApplicationElf => "application/x-elf",
      MimeType::ApplicationDosMZExe => "application/x-msdownload",
      MimeType::VideoAvi => "video/x-msvideo",
      MimeType::VideoMpeg => "video/mpeg",
      MimeType::VideoMpegTransportStream => "video/mp2t",
      MimeType::Video3gpp => "video/3gpp",
      MimeType::Video3gpp2 => "video/3gpp2",
      MimeType::ImageAvif => "image/avif",
      MimeType::ImageApng => "image/apng",
      MimeType::ImageTiff => "image/tiff",
      MimeType::ImageHeic => "image/heic",
      MimeType::AudioAac => "audio/aac",
      MimeType::AudioMidi => "audio/midi",
      MimeType::AudioMpeg => "audio/mpa",
      MimeType::AudioOgg => "audio/ogg",
      MimeType::AudioWaveform => "audio/wav",
      MimeType::AudioWebm => "audio/webm",
      MimeType::Audio3gpp => "audio/3gpp",
      MimeType::Audio3gpp2 => "audio/3gpp2",
      MimeType::AudioMp4 => "audio/mp4",
      MimeType::AudioMp3 => "audio/mpeg",
      MimeType::TextCsv => "text/csv",
      MimeType::TextCalendar => "text/calendar",
      MimeType::ApplicationYaml => "application/yaml",
      MimeType::TextLua => "text/x-lua",
      MimeType::ApplicationLuaBytecode => "application/x-lua-bytecode",
      MimeType::ApplicationXz => "application/x-xz",
      MimeType::Other(_, _) => return None,
    })
  }

  /// returns the &str representation of the mime type.
  pub fn as_str(&self) -> &str {
    match self {
      MimeType::TextCss => "text/css",
      MimeType::TextHtml => "text/html",
      MimeType::TextJavaScript => "text/javascript",
      MimeType::TextRust => "text/rust",
      MimeType::TextPython => "text/x-python",
      MimeType::TextPlain => "text/plain",
      MimeType::ImageBmp => "image/bmp",
      MimeType::ImageGif => "image/gif",
      MimeType::ImageJpeg => "image/jpeg",
      MimeType::ImagePng => "image/png",
      MimeType::ImageQoi => "image/qoi",
      MimeType::ImageWebp => "image/webp",
      MimeType::ImageSvg => "image/svg+xml",
      MimeType::ImageIcon => "image/vnd.microsoft.icon",
      MimeType::ApplicationOctetStream => "application/octet-stream",
      MimeType::ApplicationJson => "application/json",
      MimeType::ApplicationPdf => "application/pdf",
      MimeType::ApplicationZip => "application/zip",
      MimeType::VideoMp4 => "video/mp4",
      MimeType::VideoOgg => "video/ogg",
      MimeType::VideoWebm => "video/webm",
      MimeType::FontTtf => "font/ttf",
      MimeType::FontOtf => "font/otf",
      MimeType::FontWoff => "font/woff",
      MimeType::FontWoff2 => "font/woff2",
      MimeType::ApplicationAbiWord => "application/x-abiword",
      MimeType::ApplicationFreeArc => "application/x-freearc",
      MimeType::ApplicationAmazonEbook => "application/vnd.amazon.ebook",
      MimeType::ApplicationBzip => "application/x-bzip",
      MimeType::ApplicationBzip2 => "application/x-bzip2",
      MimeType::ApplicationCDAudio => "application/x-cdf",
      MimeType::ApplicationCShell => "application/x-csh",
      MimeType::ApplicationMicrosoftWord => "application/msword",
      MimeType::ApplicationMicrosoftWordXml => {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
      }
      MimeType::ApplicationMicrosoftInstaller => "application/x-ms-installer",
      MimeType::ApplicationMicrosoftFont => "application/vnd.ms-fontobject",
      MimeType::ApplicationEpub => "application/epub+zip",
      MimeType::ApplicationGzip => "application/gzip",
      MimeType::ApplicationJar => "application/java-archive",
      MimeType::ApplicationJavaClass => "application/x-java-class",
      MimeType::ApplicationJsonLd => "application/ld+json",
      MimeType::ApplicationAppleInstallerPackage => "application/vnd.apple.installer+xml",
      MimeType::ApplicationAppleMachBinary => "application/x-mach-binary",
      MimeType::ApplicationOpenDocumentPresentation => {
        "application/vnd.oasis.opendocument.presentation"
      }
      MimeType::ApplicationOpenDocumentSpreadsheet => {
        "application/vnd.oasis.opendocument.spreadsheet"
      }
      MimeType::ApplicationOpenDocumentText => "application/vnd.oasis.opendocument.text",
      MimeType::ApplicationOgg => "application/ogg",
      MimeType::ApplicationPhp => "application/x-httpd-php",
      MimeType::ApplicationMicrosoftPowerpoint => "application/vnd.ms-powerpoint",
      MimeType::ApplicationMicrosoftPowerpointXml => {
        "application/vnd.openxmlformats-officedocument.presentationml.presentation"
      }
      MimeType::ApplicationRar => "application/vnd.rar",
      MimeType::ApplicationRichText => "application/rtf",
      MimeType::ApplicationBourneShell => "application/x-sh",
      MimeType::ApplicationTapeArchive => "application/x-tar",
      MimeType::ApplicationMicrosoftVisio => "application/vnd.visio",
      MimeType::ApplicationXHtml => "application/xhtml+xml",
      MimeType::ApplicationMicrosoftExcel => "application/vnd.ms-excel",
      MimeType::ApplicationMicrosoftExcelXml => {
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
      }
      MimeType::ApplicationXml => "application/xml",
      MimeType::ApplicationXul => "application/vnd.mozilla.xul+xml",
      MimeType::ApplicationDicom => "application/dicom",
      MimeType::Application7Zip => "application/x-7z-compressed",
      MimeType::ApplicationWasm => "application/wasm",
      MimeType::ApplicationToml => "application/toml",
      MimeType::ApplicationElf => "application/x-elf",
      MimeType::ApplicationDosMZExe => "application/x-msdownload",
      MimeType::VideoAvi => "video/x-msvideo",
      MimeType::VideoMpeg => "video/mpeg",
      MimeType::VideoMpegTransportStream => "video/mp2t",
      MimeType::Video3gpp => "video/3gpp",
      MimeType::Video3gpp2 => "video/3gpp2",
      MimeType::ImageAvif => "image/avif",
      MimeType::ImageApng => "image/apng",
      MimeType::ImageTiff => "image/tiff",
      MimeType::ImageHeic => "image/heic",
      MimeType::AudioAac => "audio/aac",
      MimeType::AudioMidi => "audio/midi",
      MimeType::AudioMpeg => "audio/mpa",
      MimeType::AudioOgg => "audio/ogg",
      MimeType::AudioWaveform => "audio/wav",
      MimeType::AudioWebm => "audio/webm",
      MimeType::Audio3gpp => "audio/3gpp",
      MimeType::Audio3gpp2 => "audio/3gpp2",
      MimeType::AudioMp4 => "audio/mp4",
      MimeType::AudioMp3 => "audio/mpeg",
      MimeType::TextCsv => "text/csv",
      MimeType::TextCalendar => "text/calendar",
      MimeType::ApplicationYaml => "application/yaml",
      MimeType::TextLua => "text/x-lua",
      MimeType::ApplicationLuaBytecode => "application/x-lua-bytecode",
      MimeType::ApplicationXz => "application/x-xz",
      MimeType::Other(_, data) => data.as_str(),
    }
  }

  /// returns the AcceptQualityMimeType for this MimeType with the given QValue
  pub const fn into_accept(self, q: QValue, mime_charset: MimeCharset) -> AcceptQualityMimeType {
    AcceptQualityMimeType::from_mime(self, q, mime_charset)
  }

  /// Parses the string value and returns a mime type.
  /// Returns none for invalid mime types.
  pub fn parse<T: AsRef<str>>(value: T) -> Option<Self> {
    let value = value.as_ref();
    if value.bytes().any(|b| b.is_ascii_uppercase()) {
      return Self::parse(value.to_ascii_lowercase());
    }

    Some(match value {
      "text/css" => MimeType::TextCss,
      "text/html" => MimeType::TextHtml,
      "text/javascript" => MimeType::TextJavaScript,
      "text/rust" => MimeType::TextRust,
      "text/x-rust" => MimeType::TextRust,
      "text/x-python" => MimeType::TextPython,
      "text/python" => MimeType::TextPython,
      "text/plain" => MimeType::TextPlain,
      "image/bmp" => MimeType::ImageBmp,
      "image/gif" => MimeType::ImageGif,
      "image/jpeg" => MimeType::ImageJpeg,
      "image/png" => MimeType::ImagePng,
      "image/qoi" => MimeType::ImageQoi,
      "image/webp" => MimeType::ImageWebp,
      "image/svg+xml" => MimeType::ImageSvg,
      "image/vnd.microsoft.icon" => MimeType::ImageIcon,
      "application/octet-stream" => MimeType::ApplicationOctetStream,
      "application/json" => MimeType::ApplicationJson,
      "application/pdf" => MimeType::ApplicationPdf,
      "application/zip" => MimeType::ApplicationZip,
      "video/mp4" => MimeType::VideoMp4,
      "video/ogg" => MimeType::VideoOgg,
      "video/webm" => MimeType::VideoWebm,
      "font/ttf" => MimeType::FontTtf,
      "font/otf" => MimeType::FontOtf,
      "font/woff" => MimeType::FontWoff,
      "font/woff2" => MimeType::FontWoff2,
      "application/x-abiword" => MimeType::ApplicationAbiWord,
      "application/x-freearc" => MimeType::ApplicationFreeArc,
      "application/vnd.amazon.ebook" => MimeType::ApplicationAmazonEbook,
      "application/x-bzip" => MimeType::ApplicationBzip,
      "application/x-bzip2" => MimeType::ApplicationBzip2,
      "application/x-cdf" => MimeType::ApplicationCDAudio,
      "application/x-csh" => MimeType::ApplicationCShell,
      "application/msword" => MimeType::ApplicationMicrosoftWord,
      "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => {
        MimeType::ApplicationMicrosoftWordXml
      }
      "application/x-ms-installer" => MimeType::ApplicationMicrosoftInstaller,
      "application/x-msi" => MimeType::ApplicationMicrosoftInstaller,
      "application/x-windows-installer" => MimeType::ApplicationMicrosoftInstaller,
      "application/vnd.ms-fontobject" => MimeType::ApplicationMicrosoftFont,
      "application/epub+zip" => MimeType::ApplicationEpub,
      "application/gzip" => MimeType::ApplicationGzip,
      "application/java-archive" => MimeType::ApplicationJar,
      "application/x-java-class" => MimeType::ApplicationJavaClass,
      "application/ld+json" => MimeType::ApplicationJsonLd,
      "application/vnd.apple.installer+xml" => MimeType::ApplicationAppleInstallerPackage,
      "application/x-mach-binary" => MimeType::ApplicationAppleMachBinary,
      "application/vnd.oasis.opendocument.presentation" => {
        MimeType::ApplicationOpenDocumentPresentation
      }
      "application/vnd.oasis.opendocument.spreadsheet" => {
        MimeType::ApplicationOpenDocumentSpreadsheet
      }
      "application/vnd.oasis.opendocument.text" => MimeType::ApplicationOpenDocumentText,
      "application/ogg" => MimeType::ApplicationOgg,
      "application/x-httpd-php" => MimeType::ApplicationPhp,
      "application/vnd.ms-powerpoint" => MimeType::ApplicationMicrosoftPowerpoint,
      "application/vnd.openxmlformats-officedocument.presentationml.presentation" => {
        MimeType::ApplicationMicrosoftPowerpointXml
      }
      "application/vnd.rar" => MimeType::ApplicationRar,
      "application/rtf" => MimeType::ApplicationRichText,
      "application/x-sh" => MimeType::ApplicationBourneShell,
      "application/x-tar" => MimeType::ApplicationTapeArchive,
      "application/vnd.visio" => MimeType::ApplicationMicrosoftVisio,
      "application/xhtml+xml" => MimeType::ApplicationXHtml,
      "application/vnd.ms-excel" => MimeType::ApplicationMicrosoftExcel,
      "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => {
        MimeType::ApplicationMicrosoftExcelXml
      }
      "application/xml" => MimeType::ApplicationXml,
      "application/vnd.mozilla.xul+xml" => MimeType::ApplicationXul,
      "application/dicom" => MimeType::ApplicationDicom,
      "application/x-7z-compressed" => MimeType::Application7Zip,
      "application/wasm" => MimeType::ApplicationWasm,
      "application/toml" => MimeType::ApplicationToml,
      "application/x-elf" => MimeType::ApplicationElf,
      "application/x-msdownload"
      | "application/exe"
      | "application/x-exe"
      | "application/win32-exe" => MimeType::ApplicationDosMZExe,
      "video/x-msvideo" => MimeType::VideoAvi,
      "video/mpeg" => MimeType::VideoMpeg,
      "video/mp2t" => MimeType::VideoMpegTransportStream,
      "video/3gpp" => MimeType::Video3gpp,
      "video/3gpp2" => MimeType::Video3gpp2,
      "audio/3gpp" => MimeType::Audio3gpp,
      "audio/3gpp2" => MimeType::Audio3gpp2,
      "audio/mp4" => MimeType::AudioMp4,
      "audio/mpeg" => MimeType::AudioMp3,
      "image/avif" => MimeType::ImageAvif,
      "image/apng" => MimeType::ImageApng,
      "image/tiff" => MimeType::ImageTiff,
      "image/heic" => MimeType::ImageHeic,
      "audio/aac" => MimeType::AudioAac,
      "audio/midi" => MimeType::AudioMidi,
      "audio/mpa" => MimeType::AudioMpeg,
      "audio/ogg" => MimeType::AudioOgg,
      "audio/wav" => MimeType::AudioWaveform,
      "audio/webm" => MimeType::AudioWebm,
      "text/csv" => MimeType::TextCsv,
      "text/calendar" => MimeType::TextCalendar,
      "application/yaml" => MimeType::ApplicationYaml,
      "text/x-lua" => MimeType::TextLua,
      "application/x-lua-bytecode" => MimeType::ApplicationLuaBytecode,
      "application/x-xz" => MimeType::ApplicationXz,
      other => {
        if other.starts_with('/') || other.ends_with('/') {
          return None;
        }

        let mut found_slash = false;
        for char in other.bytes() {
          if char == b'/' {
            if found_slash {
              return None;
            }
            found_slash = true;
            continue;
          }

          if !check_header_byte(char) {
            return None;
          }
        }

        if !found_slash {
          return None;
        }

        if let Some(grp) = MimeGroup::parse(other) {
          MimeType::Other(grp, other.to_string())
        } else {
          // We already do a superset of validations, this case is impossible.
          crate::util::unreachable()
        }
      }
    })
  }
}

impl Display for MimeType {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.as_str())
  }
}

const fn check_header_byte(char: u8) -> bool {
  if char <= 31 {
    //Ascii control characters, not allowed here!
    return false;
  }

  if char & 0b1000_0000 != 0 {
    //Multibyte utf-8 not permitted, this must be ascii!
    return false;
  }

  //TODO actually lookup the RFC and verify what exact printable characters are permitted here.
  !matches!(
    char,
    b'*'
      | b'('
      | b')'
      | b':'
      | b'<'
      | b'>'
      | b'?'
      | b'@'
      | b'['
      | b']'
      | b'\\'
      | b'{'
      | b'}'
      | 0x7F
  )
}

impl From<MimeType> for AcceptMimeType {
  fn from(value: MimeType) -> Self {
    AcceptMimeType::Specific(value)
  }
}

impl From<&MimeType> for AcceptMimeType {
  fn from(value: &MimeType) -> Self {
    AcceptMimeType::Specific(value.clone())
  }
}

impl From<MimeGroup> for AcceptMimeType {
  fn from(value: MimeGroup) -> Self {
    AcceptMimeType::GroupWildcard(value)
  }
}

impl From<&MimeGroup> for AcceptMimeType {
  fn from(value: &MimeGroup) -> Self {
    AcceptMimeType::GroupWildcard(value.clone())
  }
}

impl From<MimeType> for MimeGroup {
  fn from(value: MimeType) -> Self {
    value.mime_group().clone()
  }
}

impl From<&MimeType> for MimeGroup {
  fn from(value: &MimeType) -> Self {
    value.mime_group().clone()
  }
}

impl From<AcceptQualityMimeType> for AcceptMimeType {
  fn from(value: AcceptQualityMimeType) -> Self {
    value.value
  }
}

#[cfg(test)]
mod tests {
  use crate::http::mime::QValue;

  /// Shutup clippy.
  #[macro_export]
  macro_rules! test_qvalue {
    ($input:expr, $expected:expr) => {
      let q = QValue($input);
      assert_eq!(q.as_str(), $expected);
    };
  }

  #[test]
  fn constutil() {
    // Only covering/testing some edge cases as a sanity check. See the proc macro for the full generation.
    test_qvalue!(0, "0.0");
    test_qvalue!(1, "0.001");
    test_qvalue!(10, "0.01");
    test_qvalue!(999, "0.999");
    test_qvalue!(1000, "1.0");
  }
}

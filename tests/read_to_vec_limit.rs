use std::io::{ErrorKind, Write};
use tii::RequestBody;

const LIMIT: usize = 64 * 1024;

fn gzip(data: &[u8]) -> Vec<u8> {
  let mut encoder = libflate::gzip::Encoder::new(Vec::new()).unwrap();
  encoder.write_all(data).unwrap();
  encoder.finish().into_result().unwrap()
}

fn chunked(body: &[u8]) -> Vec<u8> {
  let mut out = format!("{:x}\r\n", body.len()).into_bytes();
  out.extend_from_slice(body);
  out.extend_from_slice(b"\r\n0\r\n\r\n");
  out
}

/// The same data in every encoding a request body can have.
fn bodies(data: &[u8]) -> [RequestBody; 5] {
  let zipped = gzip(data);
  let zipped_len = zipped.len() as u64;
  [
    RequestBody::new_with_data_ref(data),
    RequestBody::new_chunked(std::io::Cursor::new(chunked(data))),
    RequestBody::new_gzip_chunked(std::io::Cursor::new(chunked(&zipped))).unwrap(),
    RequestBody::new_gzip_with_uncompressed_length(
      std::io::Cursor::new(zipped.clone()),
      data.len() as u64,
    )
    .unwrap(),
    RequestBody::new_gzip_with_compressed_content_length(std::io::Cursor::new(zipped), zipped_len)
      .unwrap(),
  ]
}

#[test]
fn reads_body_up_to_the_limit() {
  let data = vec![b'X'; LIMIT];
  for body in bodies(&data) {
    assert_eq!(body.read_to_vec(LIMIT).unwrap(), data, "{body:?}");
  }
}

#[test]
fn rejects_body_over_the_limit() {
  for body in bodies(&vec![b'X'; LIMIT + 1]) {
    assert_eq!(body.read_to_vec(LIMIT).unwrap_err().kind(), ErrorKind::InvalidData, "{body:?}");
  }
}

#[test]
fn usize_max_reads_everything() {
  let data = vec![b'X'; LIMIT + 1];
  for body in bodies(&data) {
    assert_eq!(body.read_to_vec(usize::MAX).unwrap(), data, "{body:?}");
  }
}

#[test]
fn zero_limit_accepts_only_an_empty_body() {
  assert!(RequestBody::new_with_data_ref([]).read_to_vec(0).unwrap().is_empty());
  assert!(RequestBody::new_with_data_ref([1]).read_to_vec(0).is_err());
}

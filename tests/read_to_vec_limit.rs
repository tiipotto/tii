use std::io::Write;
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
fn reads_body_below_the_limit() {
  let data = vec![b'X'; LIMIT - 1];
  for body in bodies(&data) {
    assert_eq!(body.read_to_vec(LIMIT).unwrap(), data, "{body:?}");
  }
}

#[test]
fn reads_body_up_to_the_limit() {
  let data = vec![b'X'; LIMIT];
  for body in bodies(&data) {
    assert_eq!(body.read_to_vec(LIMIT).unwrap(), data, "{body:?}");
  }
}

#[test]
fn reads_only_limit_with_body_over_the_limit() {
  for body in bodies(&vec![b'X'; LIMIT + 1]) {
    assert_eq!(body.read_to_vec(LIMIT).unwrap().len(), LIMIT);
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
fn zero_limit_yields_empty_vec() {
  let data = vec![b'X'; LIMIT];
  for body in bodies(&data) {
    assert_eq!(body.read_to_vec(0).unwrap().as_slice(), &[]);
  }
}

#[test]
fn multiple_reads_yield_everything() {
  let part_one = &[b'A'; LIMIT];
  let part_two = &[b'B'; LIMIT];
  let part_three = &[b'C'; LIMIT - 64];
  let mut data = Vec::new();
  data.extend_from_slice(part_one);
  data.extend_from_slice(part_two);
  data.extend_from_slice(part_three);

  for body in bodies(&data) {
    assert_eq!(body.read_to_vec(LIMIT).unwrap().as_slice(), part_one);
    assert_eq!(body.read_to_vec(LIMIT).unwrap().as_slice(), part_two);
    assert_eq!(body.read_to_vec(LIMIT).unwrap().as_slice(), part_three);
  }
}

use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

#[derive(Debug, Error)]
pub enum FramingError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("frame length {0} exceeds maximum allowed {1}")]
    FrameTooLarge(usize, usize),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

pub async fn write_raw_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    payload: &[u8],
    max_len: usize,
) -> Result<(), FramingError> {
    if payload.len() > max_len {
        return Err(FramingError::FrameTooLarge(payload.len(), max_len));
    }
    let len_bytes = (payload.len() as u32).to_be_bytes();
    writer.write_all(&len_bytes).await?;
    writer.write_all(payload).await?;
    writer.flush().await?;
    Ok(())
}

pub async fn read_raw_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
    max_len: usize,
) -> Result<Vec<u8>, FramingError> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > max_len {
        return Err(FramingError::FrameTooLarge(len, max_len));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).await?;
    Ok(payload)
}

pub async fn write_json_frame<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    value: &T,
    max_len: usize,
) -> Result<(), FramingError> {
    let bytes = serde_json::to_vec(value)?;
    write_raw_frame(writer, &bytes, max_len).await
}

pub async fn read_json_frame<R: AsyncRead + Unpin, T: DeserializeOwned>(
    reader: &mut R,
    max_len: usize,
) -> Result<T, FramingError> {
    let bytes = read_raw_frame(reader, max_len).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ControlMessage, MouseMoveDatagram, VIDEO_FLAG_KEYFRAME, VideoFrameHeader};

    #[tokio::test]
    async fn json_frame_roundtrip_and_size_limit() {
        let msg = ControlMessage::Ping { client_time_ms: 42 };
        let mut buf = Vec::new();
        write_json_frame(&mut buf, &msg, 1024).await.unwrap();

        let mut cursor = std::io::Cursor::new(buf.clone());
        let decoded: ControlMessage = read_json_frame(&mut cursor, 1024).await.unwrap();
        match decoded {
            ControlMessage::Ping { client_time_ms } => assert_eq!(client_time_ms, 42),
            other => panic!("unexpected: {other:?}"),
        }

        // Enforce strict DoS max frame size
        let mut cursor2 = std::io::Cursor::new(buf);
        assert!(matches!(
            read_json_frame::<_, ControlMessage>(&mut cursor2, 4).await,
            Err(FramingError::FrameTooLarge(_, 4))
        ));
    }

    #[test]
    fn binary_video_header_and_mouse_datagram_roundtrip() {
        let hdr = VideoFrameHeader {
            frame_id: 99,
            pts_us: 123456789,
            width: 1920,
            height: 1080,
            flags: VIDEO_FLAG_KEYFRAME,
            payload_len: 42000,
        };
        let encoded = hdr.encode();
        assert_eq!(VideoFrameHeader::decode(&encoded).unwrap(), hdr);

        let dg = MouseMoveDatagram {
            relative: true,
            seq: 777,
            x: -12.5,
            y: 8.25,
        };
        let dg_bytes = dg.encode();
        assert_eq!(MouseMoveDatagram::decode(&dg_bytes).unwrap(), dg);
    }
}

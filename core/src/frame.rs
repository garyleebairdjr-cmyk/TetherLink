use crate::{proto, Result};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const MAX_FRAME: usize = 4 * 1024 * 1024;

pub async fn read<R: AsyncRead + Unpin>(r: &mut R) -> Result<Value> {
    read_max(r, MAX_FRAME).await
}

/// Like `read` with a smaller limit, for peers that are not authenticated yet.
pub async fn read_max<R: AsyncRead + Unpin>(r: &mut R, max: usize) -> Result<Value> {
    let n = r.read_u32().await? as usize;
    if n > max {
        return Err(proto(format!("frame of {n} bytes is too large")));
    }
    // Grow as bytes arrive, so a bogus length alone cannot make us allocate.
    let mut buf = Vec::with_capacity(n.min(64 * 1024));
    (&mut *r).take(n as u64).read_to_end(&mut buf).await?;
    if buf.len() != n {
        return Err(proto("connection closed inside a frame"));
    }
    let v: Value = serde_json::from_slice(&buf)?;
    if !v["t"].is_string() {
        return Err(proto("message has no type"));
    }
    Ok(v)
}

pub async fn write<W: AsyncWrite + Unpin>(w: &mut W, v: &Value) -> Result<()> {
    let b = serde_json::to_vec(v)?;
    if b.len() > MAX_FRAME {
        return Err(proto("message too large"));
    }
    w.write_u32(b.len() as u32).await?;
    w.write_all(&b).await?;
    w.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[tokio::test]
    async fn round_trip() {
        let mut b = Vec::new();
        let v = json!({"t":"x","s":"héllo 👋"});
        write(&mut b, &v).await.unwrap();
        assert_eq!(read(&mut b.as_slice()).await.unwrap(), v);
    }
    #[tokio::test]
    async fn rejects_bad_frames() {
        assert!(read(&mut [0xff, 0xff, 0xff, 0xff].as_slice()).await.is_err());
        assert!(read(&mut [0, 0, 0, 9, b'{'].as_slice()).await.is_err());
        assert!(read(&mut [0, 0, 0, 2, b'{', b'}'].as_slice()).await.is_err());
        assert!(read(&mut [0, 0, 0, 2, b'n', b'o'].as_slice()).await.is_err());
    }
}

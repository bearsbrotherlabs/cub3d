use super::{Background, Settings};
use anyhow::{ensure, Context, Result};
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

pub fn verify(bytes: &[u8], s: &Settings) -> Result<()> {
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_limits(png::Limits {
        bytes: 80 * 1024 * 1024,
    });
    let mut reader = decoder.read_info()?;
    let header = reader.info();
    ensure!(
        (header.width, header.height) == (s.width, s.height),
        "unexpected PNG dimensions"
    );
    ensure!(
        header.bit_depth == png::BitDepth::Eight
            && matches!(
                header.color_type,
                png::ColorType::Rgb | png::ColorType::Rgba
            ),
        "expected RGB or RGBA"
    );
    let transparent = s.background == Background::Transparent;
    ensure!(
        !transparent || header.color_type == png::ColorType::Rgba,
        "missing alpha channel"
    );
    let mut pixels = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut pixels)?;
    reader.finish()?;
    let channels = frame.color_type.samples();
    let pixels = &pixels[..frame.buffer_size()];
    if transparent {
        let (rgba, _) = pixels.as_chunks::<4>();
        ensure!(rgba.iter().any(|p| p[3] == 0), "no transparent background");
        ensure!(rgba.iter().any(|p| p[3] > 0), "no visible foreground");
    } else {
        ensure!(
            pixels
                .chunks_exact(channels)
                .all(|p| channels == 3 || p[3] == 255),
            "expected opaque background"
        );
        ensure!(
            pixels.chunks_exact(channels).any(|p| p[..3] != pixels[..3]),
            "blank capture"
        );
    }
    Ok(())
}

pub fn check(path: &Path) -> Result<()> {
    ensure!(path.file_name().is_some(), "choose an output subdirectory");
    let mut prefix = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => anyhow::bail!("parent traversal in output"),
            Component::Normal(name) => {
                let text = name.to_string_lossy();
                ensure!(
                    !text.contains([':', '\\']) && !text.ends_with(['.', ' ']),
                    "unsafe output component"
                );
            }
            #[cfg(windows)]
            Component::Prefix(p) => ensure!(
                matches!(
                    p.kind(),
                    std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
                ) && path.is_absolute(),
                "expected local disk"
            ),
            _ => {}
        }
        prefix.push(part);
        match prefix.symlink_metadata() {
            Ok(m) => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        m.file_attributes() & 0x400 == 0,
                        "output contains a reparse point"
                    );
                }
                ensure!(m.is_dir(), "output contains a file or symbolic link");
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    for name in ["frame.png", "capture.json"] {
        ensure!(
            matches!(path.join(name).symlink_metadata(),Err(e) if e.kind()==io::ErrorKind::NotFound),
            "refusing to overwrite {name}"
        );
    }
    Ok(())
}

pub fn publish(out: &Path, png: &[u8], manifest: &[u8]) -> Result<()> {
    check(out)?;
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".cub3d-")
        .tempdir_in(parent)?;
    let frame = stage.path().join("frame.png");
    let report = stage.path().join("capture.json");
    fs::write(&frame, png)?;
    fs::write(&report, manifest)?;
    if !out.try_exists()? {
        return fs::rename(stage.path(), out).context("cannot publish capture directory");
    }
    // Existing destination: publish complete files without replacement, manifest last.
    let dest = out.join("frame.png");
    fs::hard_link(frame, &dest)?;
    if let Err(e) = fs::hard_link(report, out.join("capture.json")) {
        fs::remove_file(dest)?;
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_overwrite_or_escape() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        for existing in [true, false] {
            let dir = tmp.path().join(existing.to_string());
            if existing {
                fs::create_dir(&dir)?
            }
            publish(&dir, b"original", b"report")?;
            assert!(publish(&dir, b"second", b"second").is_err());
            assert_eq!(fs::read(dir.join("frame.png"))?, b"original");
            assert_eq!(fs::read(dir.join("capture.json"))?, b"report");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path().join("true"), tmp.path().join("link"))?;
            assert!(check(&tmp.path().join("link/new")).is_err());
        }
        Ok(())
    }
    #[test]
    fn alpha_and_dimensions() -> Result<()> {
        let mut s = Settings {
            width: 2,
            height: 1,
            ..Settings::for_target(true)
        };
        for (alpha, ok) in [
            ([0, 255], true),
            ([0, 1], true),
            ([0, 0], false),
            ([1, 255], false),
            ([255, 255], false),
        ] {
            let mut bytes = vec![];
            let mut enc = png::Encoder::new(&mut bytes, 2, 1);
            enc.set_color(png::ColorType::Rgba);
            enc.write_header()?
                .write_image_data(&[1, 2, 3, alpha[0], 1, 2, 3, alpha[1]])?;
            assert_eq!(verify(&bytes, &s).is_ok(), ok);
            s.width = 3;
            assert!(verify(&bytes, &s).is_err());
            s.width = 2;
            s.background = Background::Dark;
            assert!(verify(&bytes, &s).is_err());
            s.background = Background::Transparent;
        }
        assert!(verify(b"broken", &s).is_err());
        Ok(())
    }
}

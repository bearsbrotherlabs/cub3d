use std::{fs, path::Path};

use anyhow::{ensure, Context, Result};

use crate::{
    mesh::{load, Mesh},
    stats::mesh_stats,
};

type Point = [f32; 3];
type Color = [u8; 3];
const BG: Color = [20, 24, 32];
const RULE: Color = [38, 47, 61];
const TEXT: Color = [191, 211, 230];
const X: Point = [1., 0., 0.];
const Y: Point = [0., 1., 0.];
const Z: Point = [0., 0., 1.];

pub fn write(path: &Path, out: &Path, size: u32, wireframe: bool) -> Result<()> {
    let (mut mesh, glb) =
        load(path).with_context(|| format!("cannot render {}", path.display()))?;
    if glb.is_some() {
        mesh.rotate_y_up_to_z_up();
    } else if mesh.unit != "millimeter" {
        let mm = match mesh.unit.as_str() {
            "micron" => 0.001,
            "centimeter" => 10.,
            "inch" => 25.4,
            "foot" => 304.8,
            "meter" => 1000.,
            unit => anyhow::bail!("unsupported 3MF unit {unit}"),
        };
        for coordinate in mesh.vertices.iter_mut().flatten() {
            *coordinate *= mm;
        }
        mesh.unit = "millimeter".into();
    }
    let bytes = render(&mesh, size, wireframe)?;
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create output directory {}", parent.display()))?;
    }
    if out
        .try_exists()
        .with_context(|| format!("cannot inspect {}", out.display()))?
    {
        ensure!(
            out.canonicalize()? != path.canonicalize()?,
            "--out would overwrite the input mesh {}",
            path.display()
        );
    }
    fs::write(out, bytes).with_context(|| format!("cannot write {}", out.display()))
}

fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross([x, y, z]: Point, [a, b, c]: Point) -> Point {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn unit(v: Point) -> Point {
    let length = dot(v, v).sqrt().max(f32::MIN_POSITIVE);
    v.map(|c| c / length)
}

struct View {
    right: Point,
    up: Point,
    eye: Point,
}

impl View {
    fn new(eye: Point, vertical: Point) -> Self {
        let eye = unit(eye);
        let right = unit(cross(vertical, eye));
        Self {
            right,
            up: cross(eye, right),
            eye,
        }
    }

    // Pixel Y increases downwards. Larger depth is nearer the camera.
    fn project(&self, p: Point, x: f32, y: f32, scale: f32) -> Point {
        [
            x + dot(p, self.right) * scale,
            y - dot(p, self.up) * scale,
            dot(p, self.eye) * scale,
        ]
    }
}

struct Canvas {
    width: usize,
    pixels: Vec<Color>,
    depth: Vec<f32>,
}

impl Canvas {
    fn put(&mut self, x: usize, y: usize, color: Color) {
        if x < self.width && y < self.width {
            self.pixels[y * self.width + x] = color;
        }
    }

    fn line(&mut self, a: Point, b: Point, color: Color) {
        let [dx, dy, _] = sub(b, a);
        let steps = dx.abs().max(dy.abs()).ceil().max(1.) as usize;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            self.put(
                (a[0] + dx * t).round() as usize,
                (a[1] + dy * t).round() as usize,
                color,
            );
        }
    }

    fn triangle(&mut self, [a, b, c]: [Point; 3], wireframe: bool) {
        let normal = cross(sub(b, a), sub(c, a));
        let area = normal[2];
        if area.abs() < 1e-6 {
            return;
        }
        // Orient the face toward the viewer regardless of winding.
        let [nx, ny, nz] = unit(normal).map(|v| v * area.signum());
        let light = (-0.52 * nx - 0.69 * ny + 0.5 * nz).max(0.);
        let rim = (1. - nz).powi(2);
        let color = [
            (68. + 144. * light + 28. * rim) as u8,
            (116. + 111. * light + 32. * rim) as u8,
            (159. + 78. * light + 40. * rim) as u8,
        ];
        let edge_color = color.map(|v| (v as f32 * 0.66) as u8);
        let edges = [(b, c), (c, a), (a, b)];
        // Edge functions give both barycentric weights and pixel distances
        // to the sides, so hidden edges never need a second drawing pass.
        let limits = edges.map(|(p, q)| 0.65 * (p[0] - q[0]).hypot(p[1] - q[1]));
        let range = |i: usize| {
            let lo = a[i].min(b[i]).min(c[i]).ceil() as usize;
            let hi = a[i].max(b[i]).max(c[i]).floor() as usize;
            lo..=hi
        };
        for y in range(1) {
            for x in range(0) {
                let [u, v, w] = edges.map(|(p, q)| {
                    ((q[0] - p[0]) * (y as f32 - p[1]) - (q[1] - p[1]) * (x as f32 - p[0]))
                        * area.signum()
                });
                if u < 0. || v < 0. || w < 0. {
                    continue;
                }
                let depth = (u * a[2] + v * b[2] + w * c[2]) / area.abs();
                let index = y * self.width + x;
                if depth > self.depth[index] {
                    self.depth[index] = depth;
                    self.pixels[index] =
                        if wireframe && (u < limits[0] || v < limits[1] || w < limits[2]) {
                            edge_color
                        } else {
                            color
                        };
                }
            }
        }
    }

    fn text(&mut self, x: usize, y: usize, s: &str, k: usize, color: Color) {
        for (i, ch) in s.bytes().enumerate() {
            for (col, bits) in glyph(ch).into_iter().enumerate() {
                for row in 0..7 {
                    if bits & (1 << row) != 0 {
                        for dy in 0..k {
                            for dx in 0..k {
                                self.put(x + (6 * i + col) * k + dx, y + row * k + dy, color);
                            }
                        }
                    }
                }
            }
        }
    }

    fn triad(&mut self, view: &View, top: f32, k: usize) {
        let s = k as f32;
        let origin = [self.width as f32 - 20. * s, top + 24. * s, 0.];
        for (axis, name, color) in [
            (X, "X", [255, 113, 109]),
            (Y, "Y", [115, 219, 147]),
            (Z, "Z", [100, 170, 255]),
        ] {
            let tip = |d| view.project(axis, origin[0], origin[1], d * s);
            self.line(origin, tip(12.), color);
            let [x, y, _] = tip(19.);
            self.text((x - 2. * s) as usize, (y - 3. * s) as usize, name, k, color);
        }
    }
}

fn render(mesh: &Mesh, size: u32, wireframe: bool) -> Result<Vec<u8>> {
    ensure!((256..=4096).contains(&size), "size must be 256..=4096");
    ensure!(!mesh.triangles.is_empty(), "mesh has no triangles");
    let stats = mesh_stats(mesh);
    ensure!(stats.nan_vertices == 0, "mesh contains non-finite vertices");
    let dims = stats
        .bbox_size_mm
        .or(stats.bbox_size_m)
        .context("missing dimensions")?;
    let min = stats
        .bbox_min_mm
        .or(stats.bbox_min_m)
        .context("missing bounds")?;
    let span = dims.into_iter().fold(0., f64::max);
    ensure!(span.is_finite(), "mesh bounds overflow");
    // Center and normalize in f64 before reducing precision for rasterization.
    let span = if span == 0. { 1. } else { span };
    let half = dims.map(|d| (d / span * 0.5) as f32);
    let vertices: Vec<Point> = mesh
        .vertices
        .iter()
        .map(|v| std::array::from_fn(|i| ((v[i] - min[i]) / span) as f32 - half[i]))
        .collect();
    let corners: [Point; 8] = std::array::from_fn(|n| {
        std::array::from_fn(|i| if n & (1 << i) == 0 { -half[i] } else { half[i] })
    });
    let views = [
        ("FRONT", View::new([0., -1., 0.], Z)),
        ("RIGHT", View::new(X, Z)),
        ("TOP", View::new(Z, Y)),
        ("ISO", View::new([1., -1., 0.8], Z)),
    ];

    let width = size as usize;
    let k = (width / 420).max(1);
    let [x, y, z] = dims;
    let bounds = if mesh.unit == "meter" {
        crate::diagnostics::meter_bounds(dims)
    } else {
        format!("{x:?} x {y:?} x {z:?} mm")
    };
    let plural = if stats.components == 1 { "" } else { "s" };
    let counts = format!(
        "{} tris | {} shell{plural}",
        stats.triangles, stats.components
    );
    let caption = format!("{bounds} | {counts}");
    let font = k.min((width - 12) / (6 * caption.len())).max(1);
    let columns = (width - 12) / (6 * font);
    let lines = if caption.len() <= columns {
        vec![caption.as_str()]
    } else {
        bounds
            .as_bytes()
            .chunks(columns)
            .map(|chunk| std::str::from_utf8(chunk).unwrap())
            .chain([counts.as_str()])
            .collect()
    };
    let bottom = width - (10 * lines.len() + 8) * font;
    let mut image = Canvas {
        width,
        pixels: vec![BG; width * width],
        depth: vec![f32::NEG_INFINITY; width * width],
    };
    for i in 0..width {
        image.put(i, bottom / 2, RULE);
        image.put(i, bottom, RULE);
        if i < bottom {
            image.put(width / 2, i, RULE);
        }
    }
    for (i, line) in lines.iter().enumerate() {
        image.text(
            (width - 6 * font * line.len()) / 2,
            bottom + (6 + 10 * i) * font,
            line,
            font,
            TEXT,
        );
    }

    let cell_w = width as f32 / 2.;
    let cell_h = bottom as f32 / 2.;
    let mut scale = f32::INFINITY;
    for (_, view) in &views {
        for p in corners {
            let [dx, dy, _] = view.project(p, 0., 0., 1.);
            scale = scale
                .min(cell_w / dx.abs().max(0.001))
                .min(cell_h / dy.abs().max(0.001));
        }
    }
    scale *= 0.35; // 70% of the limiting span, leaving 15% on each side.
    for (i, (name, view)) in views.iter().enumerate() {
        let left = (i % 2) as f32 * cell_w;
        let top = (i / 2) as f32 * cell_h;
        let project = |p| view.project(p, left + cell_w * 0.5, top + cell_h * 0.5, scale);
        let points: Vec<_> = vertices.iter().copied().map(project).collect();
        let frame = corners.map(project);
        for n in 0..8 {
            for bit in [1, 2, 4] {
                if n & bit == 0 {
                    image.line(frame[n], frame[n | bit], [61, 79, 99]);
                }
            }
        }
        for face in &mesh.triangles {
            image.triangle(face.map(|j| points[j]), wireframe);
        }
        image.text(left as usize + 8 * k, top as usize + 7 * k, name, k, TEXT);
    }
    image.triad(&views[3].1, cell_h, k);
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, size, size);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_compression(png::Compression::Default);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(image.pixels.as_flattened())?;
        writer.finish()?;
    }
    Ok(bytes)
}

// Five columns per glyph, least significant bit at the top.
fn glyph(ch: u8) -> [u8; 5] {
    match ch {
        b'0' => [62, 81, 73, 69, 62],
        b'1' => [0, 66, 127, 64, 0],
        b'2' => [66, 97, 81, 73, 70],
        b'3' => [33, 65, 73, 77, 51],
        b'4' => [24, 20, 18, 127, 16],
        b'5' => [39, 69, 69, 69, 57],
        b'6' => [60, 74, 73, 73, 48],
        b'7' => [1, 113, 9, 5, 3],
        b'8' => [54, 73, 73, 73, 54],
        b'9' => [6, 73, 73, 41, 30],
        b'F' => [127, 9, 9, 9, 1],
        b'G' => [62, 65, 73, 73, 122],
        b'H' => [127, 8, 8, 8, 127],
        b'I' => [0, 65, 127, 65, 0],
        b'N' => [127, 4, 8, 16, 127],
        b'O' => [62, 65, 65, 65, 62],
        b'P' => [127, 9, 9, 9, 6],
        b'R' => [127, 9, 25, 41, 70],
        b'S' => [38, 73, 73, 73, 50],
        b'T' => [1, 1, 127, 1, 1],
        b'X' => [99, 20, 8, 20, 99],
        b'Y' => [3, 4, 120, 4, 3],
        b'Z' => [97, 81, 73, 69, 67],
        b'e' => [56, 84, 84, 84, 24],
        b'h' => [127, 8, 4, 4, 120],
        b'i' => [0, 68, 125, 64, 0],
        b'l' => [0, 65, 127, 64, 0],
        b'm' => [124, 4, 24, 4, 120],
        b'r' => [124, 8, 4, 4, 8],
        b's' => [72, 84, 84, 84, 32],
        b't' => [4, 63, 68, 64, 32],
        b'x' => [68, 40, 16, 40, 68],
        b'.' => [0, 96, 96, 0, 0],
        b'|' => [0, 0, 127, 0, 0],
        b'-' => [8; 5],
        _ => [0; 5],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Mesh {
        Mesh {
            weld_seams: false,
            unit: "millimeter".into(),
            vertices: (0..8)
                .map(|i| [(i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64])
                .collect(),
            triangles: vec![
                [0, 2, 3],
                [0, 3, 1],
                [4, 5, 7],
                [4, 7, 6],
                [0, 1, 5],
                [0, 5, 4],
                [2, 6, 7],
                [2, 7, 3],
                [0, 4, 6],
                [0, 6, 2],
                [1, 3, 7],
                [1, 7, 5],
            ],
        }
    }

    fn decode(bytes: &[u8], size: u32) -> Result<Vec<u8>> {
        let mut reader = png::Decoder::new(bytes).read_info()?;
        let mut pixels = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut pixels)?;
        assert_eq!((info.width, info.height), (size, size));
        assert_eq!(info.color_type, png::ColorType::Rgb);
        Ok(pixels)
    }

    #[test]
    fn cube_views_and_wireframe() -> Result<()> {
        let bytes = render(&cube(), 512, false)?;
        assert_eq!(bytes, render(&cube(), 512, false)?);
        let pixels = decode(&bytes, 512)?;
        assert_eq!(pixels[..3], BG);
        let red_axis = pixels
            .as_chunks::<3>()
            .0
            .iter()
            .position(|&rgb| rgb == [255, 113, 109])
            .unwrap();
        assert!(red_axis % 512 > 256 && red_axis / 512 > 247);
        for (x, y) in [(128, 123), (384, 123), (128, 370), (384, 370)] {
            let i = 3 * (y * 512 + x);
            assert!(pixels[i + 2] > 150 && pixels[i + 2] > pixels[i]);
        }
        let wire = decode(&render(&cube(), 512, true)?, 512)?;
        assert_ne!(pixels, wire);
        Ok(())
    }

    #[test]
    fn intersecting_faces_use_interpolated_depth() {
        let mut image = Canvas {
            width: 16,
            pixels: vec![BG; 256],
            depth: vec![f32::NEG_INFINITY; 256],
        };
        let flat = [[0., 0., 0.], [14., 0., 0.], [0., 14., 0.]];
        let tilted = [[0., 0., -7.], [14., 0., 7.], [0., 14., -7.]];
        image.triangle(tilted, false);
        image.triangle(flat, false);
        assert_eq!(image.depth[2 * 16 + 3], 0.);
        assert_eq!(image.depth[2 * 16 + 10], 3.);
        assert_ne!(image.pixels[2 * 16 + 3], image.pixels[2 * 16 + 10]);
    }

    #[test]
    fn invalid_inputs() -> Result<()> {
        for size in [255, 4097] {
            assert!(render(&cube(), size, false).is_err());
        }
        let mut mesh = cube();
        mesh.vertices[0][0] = f64::NAN;
        assert!(render(&mesh, 256, false).is_err());
        assert!(render(&Mesh::default(), 256, false).is_err());
        let dir = tempfile::tempdir()?;
        assert!(write(
            &dir.path().join("missing.3mf"),
            &dir.path().join("sheet.png"),
            512,
            false
        )
        .is_err());
        Ok(())
    }

    #[test]
    fn tiny_and_collapsed_meshes() -> Result<()> {
        let mut mesh = cube();
        for factor in [1e-200, 0.] {
            for v in mesh.vertices.iter_mut().flatten() {
                *v *= factor;
            }
            decode(&render(&mesh, 256, false)?, 256)?;
        }
        Ok(())
    }

    #[test]
    fn glb_sheet_in_meters() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("cube.Glb");
        let out = dir.path().join("sheet.png");
        fs::write(&path, crate::glb::tests::cube())?;
        write(&path, &out, 512, false)?;
        let err = write(&path, &out.join("blocked.png"), 256, false).unwrap_err();
        assert_eq!(
            err.to_string(),
            format!("cannot create output directory {}", out.display())
        );
        let mut expected = cube();
        expected.unit = "meter".into();
        expected.rotate_y_up_to_z_up();
        assert_eq!(
            decode(&fs::read(out)?, 512)?,
            decode(&render(&expected, 512, false)?, 512)?
        );
        Ok(())
    }
}

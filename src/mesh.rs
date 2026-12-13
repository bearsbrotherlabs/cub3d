use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

use anyhow::{bail, ensure, Context, Result};
use quick_xml::{
    events::{BytesStart, Event},
    Reader,
};
use zip::ZipArchive;

#[derive(Debug, Default)]
pub struct Mesh {
    pub weld_seams: bool,
    pub unit: String,
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[usize; 3]>,
}

pub fn format(path: &Path) -> Result<&'static str> {
    match path.extension().and_then(|s| s.to_str()) {
        Some(s) if s.eq_ignore_ascii_case("glb") => Ok("glb"),
        Some(s) if s.eq_ignore_ascii_case("3mf") => Ok("3mf"),
        _ => bail!("expected .3mf or .glb extension for {}", path.display()),
    }
}

pub fn load(path: &Path) -> Result<(Mesh, Option<crate::glb::GlbInfo>)> {
    if format(path)? == "glb" {
        let data =
            std::fs::read(path).with_context(|| format!("cannot open {}", path.display()))?;
        let glb = crate::glb::parse(&data)?;
        Ok((glb.mesh, Some(glb.info)))
    } else {
        Ok((load_3mf(path)?, None))
    }
}

impl Mesh {
    // Only glTF is Y-up. A meter-based 3MF is still Z-up.
    pub fn rotate_y_up_to_z_up(&mut self) {
        for v in &mut self.vertices {
            let [x, y, z] = *v;
            *v = [x, -z, y];
        }
    }
}

pub fn load_3mf(path: &Path) -> Result<Mesh> {
    read_3mf(File::open(path).with_context(|| format!("cannot open {}", path.display()))?)
}

pub fn read_3mf(input: impl std::io::Read + std::io::Seek) -> Result<Mesh> {
    let mut archive = ZipArchive::new(input)?;
    let entry = "3D/3dmodel.model";
    let name = if archive.index_for_name(entry).is_some() {
        entry
    } else {
        let mut models = archive.file_names().filter(|n| n.ends_with(".model"));
        let name = models.next().context("no .model entry in 3MF")?;
        ensure!(
            models.next().is_none(),
            "ambiguous 3MF with multiple .model entries"
        );
        name
    }
    .to_owned();
    let model = archive.by_name(&name)?;
    parse(BufReader::new(model))
}

fn attribute(tag: &BytesStart, key: &str) -> Result<String> {
    let attr = tag
        .try_get_attribute(key)?
        .with_context(|| format!("missing explicit {key} attribute"))?;
    Ok(attr.unescape_value()?.into_owned())
}

fn check_transform(tag: &BytesStart, name: &str) -> Result<()> {
    if let Some(attr) = tag.try_get_attribute("transform")? {
        let values = attr
            .unescape_value()?
            .split_whitespace()
            .map(str::parse::<f64>)
            .collect::<Result<Vec<_>, _>>()
            .with_context(|| format!("invalid {name} transform"))?;
        ensure!(
            values == [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.],
            "unsupported non-identity {name} transform"
        );
    }
    Ok(())
}

fn parse(input: impl BufRead) -> Result<Mesh> {
    let mut reader = Reader::from_reader(input);
    reader.config_mut().expand_empty_elements = true;
    let mut buf = Vec::new();
    let mut stack = Vec::new();
    let mut mesh = Mesh::default();
    let mut object = None;
    let mut item = None;
    let mut saw_mesh = false;
    loop {
        buf.clear();
        match reader.read_event_into(&mut buf)? {
            Event::Start(tag) => {
                let local = tag.local_name();
                let name = std::str::from_utf8(local.as_ref())?;
                let parent = stack.last().map(String::as_str).unwrap_or("");
                match (parent, name) {
                    ("", "model") if mesh.unit.is_empty() => {
                        mesh.unit = attribute(&tag, "unit")?;
                        ensure!(!mesh.unit.trim().is_empty(), "empty model unit");
                    }
                    ("model", "resources" | "build") | ("mesh", "vertices" | "triangles") => {}
                    ("resources", "object") => {
                        ensure!(object.is_none(), "multiple objects are unsupported");
                        check_transform(&tag, name)?;
                        object = Some(attribute(&tag, "id")?);
                    }
                    ("object", "mesh") => {
                        ensure!(!saw_mesh, "multiple meshes are unsupported");
                        check_transform(&tag, name)?;
                        saw_mesh = true;
                    }
                    ("vertices", "vertex") => {
                        let coord = |key| {
                            attribute(&tag, key)?
                                .parse::<f64>()
                                .with_context(|| format!("invalid vertex {key}"))
                        };
                        mesh.vertices.push([coord("x")?, coord("y")?, coord("z")?]);
                    }
                    ("triangles", "triangle") => {
                        let index = |key| {
                            attribute(&tag, key)?
                                .parse::<usize>()
                                .with_context(|| format!("invalid triangle {key}"))
                        };
                        mesh.triangles
                            .push([index("v1")?, index("v2")?, index("v3")?]);
                    }
                    ("build", "item") => {
                        ensure!(item.is_none(), "multiple build items are unsupported");
                        check_transform(&tag, name)?;
                        item = Some(attribute(&tag, "objectid")?);
                    }
                    (_, "components") => bail!("nested components are unsupported"),
                    _ => bail!("unsupported 3MF element <{name}> under <{parent}>"),
                }
                stack.push(name.to_owned());
            }
            Event::End(_) => {
                stack.pop();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(stack.is_empty(), "truncated 3MF model XML");
    ensure!(saw_mesh, "missing object mesh");
    ensure!(
        item == object,
        "expected one build item referencing the mesh object"
    );
    for (face, triangle) in mesh.triangles.iter().enumerate() {
        for &index in triangle {
            ensure!(
                index < mesh.vertices.len(),
                "triangle {face} vertex index {index} out of bounds for {} vertices",
                mesh.vertices.len()
            );
        }
    }
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{write::SimpleFileOptions, ZipWriter};

    const MODEL: &str = r#"<model unit="millimeter"><resources><object id="1"><mesh>
      <vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/></vertices>
      <triangles><triangle v1="0" v2="1" v3="2"/></triangles>
      </mesh></object></resources><build><item objectid="1"/></build></model>"#;

    #[test]
    fn alternate_zip_entry_and_identity_transform() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("triangle.3mf");
        let mut zip = ZipWriter::new(File::create(&path)?);
        zip.start_file("3D/triangle.model", SimpleFileOptions::default())?;
        let xml = MODEL.replace("<item ", r#"<item transform="1 0 0 0 1 0 0 0 1 0 0 0" "#);
        zip.write_all(xml.as_bytes())?;
        zip.finish()?;
        let mesh = load_3mf(&path)?;
        assert_eq!(mesh.unit, "millimeter");
        assert_eq!(mesh.vertices[2], [0., 1., 0.]);
        assert_eq!(mesh.triangles, [[0, 1, 2]]);
        Ok(())
    }

    #[test]
    fn rejects_unsupported_or_invalid_models() {
        for (from, to, message) in [
            (r#"unit="millimeter""#, "", "explicit unit"),
            (
                "</resources>",
                r#"<object id="2"/></resources>"#,
                "multiple objects",
            ),
            (
                "</build>",
                r#"<item objectid="1"/></build>"#,
                "multiple build items",
            ),
            ("<mesh>", "<components/><mesh>", "components"),
            (
                "<object ",
                r#"<object transform="1 0 0 0 1 0 0 0 1 100 0 0" "#,
                "non-identity object transform",
            ),
            (
                "<mesh>",
                r#"<mesh transform="1 0 0 0 1 0 0 0 1 100 0 0">"#,
                "non-identity mesh transform",
            ),
            (
                "<item ",
                r#"<item transform="1 0 0 0 1 0 0 0 1 1 0 0" "#,
                "non-identity",
            ),
            (r#"v3="2""#, r#"v3="3""#, "out of bounds"),
            (r#"objectid="1""#, r#"objectid="2""#, "referencing"),
            ("</model>", "", "truncated"),
        ] {
            let xml = MODEL.replace(from, to);
            let err = parse(xml.as_bytes()).unwrap_err();
            assert!(err.to_string().contains(message), "{err}");
        }
    }

    #[test]
    fn inspect_rejects_unknown_units_and_nonfinite_coordinates() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("triangle.3mf");
        for xml in [
            MODEL.replace("millimeter", "inch"),
            MODEL.replace(r#"x="1""#, r#"x="NaN""#),
        ] {
            let mut zip = ZipWriter::new(File::create(&path)?);
            zip.start_file("3D/triangle.model", SimpleFileOptions::default())?;
            zip.write_all(xml.as_bytes())?;
            zip.finish()?;
            load_3mf(&path)?;
            for json in [true, false] {
                assert!(crate::inspect::inspect(&path, json).is_err());
            }
        }
        Ok(())
    }
}

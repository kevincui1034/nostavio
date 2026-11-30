//! Compile a `.typ` file with the demo doc as `sys.inputs.doc` (dev tool for template work).
//!
//! ```sh
//! cargo run -p nv-render --example typ -- <file.typ> <out.pdf> [version_id]
//! ```

use std::path::PathBuf;

use nv_render::{Renderer, TemplateRef, TypstRenderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let src = args
        .next()
        .ok_or("usage: typ <file.typ> <out.pdf> [version]")?;
    let out = args
        .next()
        .ok_or("usage: typ <file.typ> <out.pdf> [version]")?;
    let version = args.next().unwrap_or_else(|| "v-platform".into());
    let ws = nv_core::demo::workspace();
    let doc = &ws.version(&version).ok_or("no such version")?.doc;
    let r = TypstRenderer::new(PathBuf::from("."))?;
    let t = TemplateRef {
        id: "custom".into(),
        source: Some(std::fs::read_to_string(src)?),
        ..TemplateRef::jake()
    };
    let rendered = r.render(doc, &t)?;
    std::fs::write(out, &rendered.pdf)?;
    eprintln!("{} page(s)", rendered.pages);
    Ok(())
}

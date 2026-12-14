use super::*;
use crate::{
    capture::browser_path,
    server::{start_server, Content},
};
use std::{fs, sync::Arc};

#[path = "../../tests/support/mod.rs"]
mod support;

#[test]
#[ignore = "requires Chromium and WebGL2"]
fn interactive_studio() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::create_dir(root.join("assets"))?;
    let mut manifest = String::from("schema_version=1\n[project]\ndefault_target='textured-pbr'\n");
    for name in [
        "textured-pbr",
        "animated-character",
        "transparent-material",
        "morph-targets",
        "open-edges",
        "malformed",
    ] {
        fs::copy(
            format!("fixtures/{name}.glb"),
            root.join(format!("assets/{name}.glb")),
        )?;
        manifest.push_str(&format!(
            "[targets.{name}]\ntype='asset'\npath='assets/{name}.glb'\n"
        ));
    }
    let mut png = Vec::new();
    png::Encoder::new(&mut png, 1, 1)
        .write_header()?
        .write_image_data(&[127])?;
    fs::write(root.join("front.png"), png)?;
    manifest.push_str("[references]\nfront='front.png'\n");
    let site = support::Site::serve()?;
    assert!(site.root.path().join("index.html").is_file());
    manifest.push_str(&format!(
        "[targets.live]\ntype='stage'\nurl='http://{}'\n",
        site.addr
    ));
    let path = root.join("cub3d.toml");
    fs::write(&path, manifest)?;
    let server = start_server(0, Arc::new(Content::view(None, None, Some(&path))?))?;
    let mut c = Cdp::start(&browser_path()?)?;
    let target = c.call("Target.createTarget", json!({"url":"about:blank"}))?;
    let attached = c.call(
        "Target.attachToTarget",
        json!({"targetId":target["targetId"],"flatten":true}),
    )?;
    c.session = Some(attached["sessionId"].as_str().unwrap().into());
    c.call("Runtime.enable", json!({}))?;
    c.call(
        "Emulation.setDeviceMetricsOverride",
        json!({"width":1366,"height":768,"deviceScaleFactor":1,"mobile":false}),
    )?;
    c.call("Page.navigate", json!({"url":server.url()}))?;
    let start = Instant::now();
    while c.evaluate("typeof window.studio?.then === 'function'")? != true {
        ensure!(
            start.elapsed() < Duration::from_secs(10),
            "Studio load timeout"
        );
        thread::sleep(Duration::from_millis(30));
    }
    c.evaluate("window.studio.then(()=>true)")?;
    let result=c.evaluate(r#"(async()=>{
      const $=id=>document.getElementById(id), frame=()=>new Promise(requestAnimationFrame);
      const check=(x,msg)=>{if(!x)throw Error(msg+' '+$('issues').textContent)};
      async function ready() {
        for(let i=0;i<240 && $('status').textContent==='Loading';i++)await frame();
        await frame();
        check($('status').textContent==='Ready','loading');
      }
      async function choose(name) {
        $('targets').value=name;
        $('targets').onchange();
        await ready();
        check($('targets').value===name,name);
      }
      await ready();
      check($('render').clientWidth>850,'viewport');
      check(document.elementFromPoint(innerWidth/2,innerHeight/2).tagName==='CANVAS','orbit input');
      $('modes').children[1].click();
      check(!$('left').offsetWidth&&!$('right').offsetWidth,'Play collapse');
      $('modes').children[0].click();
      $('reference').selectedIndex=1;
      $('reference').onchange();
      await $('overlay').decode();
      check(!$('overlay').hidden,'overlay');
      const ratio=()=> $('frame').clientWidth/$('frame').clientHeight;
      const locked=ratio();
      $('leftToggle').click();
      await frame();await frame();
      check(Math.abs(locked-ratio())<.01,'aspect lock');
      $('leftToggle').click();
      $('reference').selectedIndex=0;
      $('reference').onchange();
      for(const option of $('channel').options){
        $('channel').value=option.value;
        $('channel').dispatchEvent(new Event('change'));
        await ready();
      }
      $('channel').selectedIndex=0;
      $('channel').dispatchEvent(new Event('change'));
      $('cut').click();
      $('shadows').click();
      $('view').value='Iso';
      $('view').dispatchEvent(new Event('change'));
      await ready();
      $('cut').click();
      $('shadows').click();
      $('pin').click();
      await ready();
      const pinned=$('baseline').textContent;
      check(!$('divider').hidden,'pin');
      await choose('animated-character');
      check($('timeline'),'clip');
      $('rig').querySelector('button').click();
      await frame();await frame();
      check($('timeline').valueAsNumber>0,'animation');
      await choose('morph-targets');
      check($('rig').querySelector('input[type=range]'),'morph');
      $('targets').value='malformed';
      $('targets').onchange();
      await choose('transparent-material');
      await choose('open-edges');
      $('reload').click();
      await ready();
      check(pinned===$('baseline').textContent,'B changed');
      const before=$('runtime').textContent;
      $('targets').value='malformed';
      $('targets').onchange();
      while($('status').textContent==='Loading')await frame();
      check($('status').textContent==='Load failed'&&before===$('runtime').textContent,'rollback');
      const data=new DataTransfer();
      data.items.add(new File([await (await fetch('/assets/textured-pbr.glb')).blob()],'local.glb'));
      dispatchEvent(new DragEvent('drop',{dataTransfer:data}));
      await ready();
      const posts=()=>performance.getEntriesByType('resource').filter(x=>x.name.endsWith('/api/inspect-upload')).length;
      check(!$('rust').hidden && !posts(),'unexpected upload');
      $('rust').click();
      while($('rust').disabled)await frame();
      check(posts()===1&&$('report').textContent.includes('cub3d.diagnostics.v1'),'native inspection');
      await choose('live');
      check(document.querySelector('#stage iframe'),'stage mount');
      const host=await window.studio;
      check((await host.rpc('waitFrameReady',null)).ready,'interactive handshake');
      await choose('textured-pbr');
      check(!document.querySelector('#stage iframe'),'stage unmount');
      return true;
    })()"#)?;
    assert_eq!(result, true);
    Ok(())
}

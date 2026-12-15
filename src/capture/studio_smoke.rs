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
      check($('live').textContent.startsWith('Linked ('),'link status');
      const field=$('parameters').querySelector('[name=bloomStrength]');
      check(field && $('parameters').children.length===4,'stage schema');
      const base=await host.rpc('describe',null);
      for(const value of [1.5,2,2.5]){
        field.value=value;
        field.dispatchEvent(new Event('input'));
      }
      field.dispatchEvent(new Event('change'));
      const revision=async n=>{
        for(let i=0;i<120&&!$('revision').textContent.endsWith(' '+n);i++)await frame();
        check($('revision').textContent.endsWith(' '+n),'patch revision '+n);
      };
      await revision(1);
      check((await host.rpc('describe',null)).patch.active.bloomStrength===2.5,'patch');
      $('undo').click();
      await revision(2);
      check(field.valueAsNumber===1 && $('undo').disabled,'undo');
      let rejected=false;
      try { await host.rpc('applyPatch',base.patch); } catch { rejected=true; }
      check(rejected,'stale revision');
      for(let i=0;i<120&&!$('signals').textContent.includes('frameMs');i++)await frame();
      check($('signals').textContent.includes('activeParticles'),'passive signals');
      const snapshots=new DataTransfer();
      snapshots.items.add(new File([await (await fetch('/api/refs/0')).blob()],'prior.png',{type:'image/png'}));
      $('snapshot').files=snapshots.files;
      $('snapshot').onchange();
      for(let i=0;i<120&&$('still').hidden;i++)await frame();
      check(!$('divider').hidden && !$('still').hidden,'scene wipe');
      await choose('textured-pbr');
      check(!document.querySelector('#stage iframe'),'stage unmount');
      return true;
    })()"#)?;
    assert_eq!(result, true);
    let recorded = c.evaluate(r#"(async()=>{
      const $=id=>document.getElementById(id), wait=()=>new Promise(r=>setTimeout(r,50));
      $('record').click();
      for(let i=0;i<100&&$('mark').disabled;i++)await wait();
      if($('mark').disabled || $('right').offsetWidth) throw Error('record bar '+$('issues').textContent);
      dispatchEvent(new KeyboardEvent('keydown',{code:'KeyM'}));
      $('mark').click();
      await new Promise(r=>setTimeout(r,2300));
      $('stop').click();
      for(let i=0;i<160&&!$('recording').hidden;i++)await wait();
      if(!$('bundle').textContent.includes('out/reviews/'))throw Error($('issues').textContent);
      return true;
    })()"#)?;
    assert_eq!(recorded, true);
    let bundle = fs::read_dir(root.join("out/reviews"))?
        .next()
        .unwrap()?
        .path();
    let read = |name: &str| -> Result<Value> {
        Ok(serde_json::from_slice(&fs::read(bundle.join(name))?)?)
    };
    assert_eq!(
        read("markers.json")?["markers"].as_array().unwrap().len(),
        2
    );
    assert!(read("timeline.json")?["samples"].as_array().unwrap().len() > 5);
    assert_eq!(read("review.json")?["mode"], "asset");

    // Exercise focus and browser Stop Sharing without desktop or microphone access.
    c.evaluate(r#"(async()=>{
      const $=id=>document.getElementById(id), wait=()=>new Promise(r=>setTimeout(r,50));
      $('targets').value='live';
      $('targets').onchange();
      for(let i=0;i<200&&$('status').textContent==='Loading';i++)await wait();
      const canvas=document.createElement('canvas'), ctx=canvas.getContext('2d');
      window.synthetic=canvas.captureStream(30);
      window.drawTimer=setInterval(()=>ctx.fillRect(0,0,30,30),40);
      navigator.mediaDevices.getDisplayMedia=async()=>synthetic;
      navigator.mediaDevices.getUserMedia=async()=>{throw new DOMException('Denied','NotAllowedError')};
      $('tabAudio').checked=$('mic').checked=true;
      $('record').click();
      for(let i=0;i<100&&$('mark').disabled;i++)await wait();
      if(!$('notice').textContent.includes('Mic unavailable')||!$('notice').textContent.includes('Tab audio unavailable'))
        throw Error('Missing audio warnings '+$('notice').textContent);
      $('tweak').click();
      const field=$('parameters').querySelector('[name=particleCount]');
      field.value='2000';
      field.dispatchEvent(new Event('input'));
      document.querySelector('#stage iframe').focus();
      if(document.activeElement.tagName!=='IFRAME')throw Error('frame focus');
      return true;
    })()"#)?;
    for kind in ["keyDown", "keyUp"] {
        c.call(
            "Input.dispatchKeyEvent",
            json!({"type":kind,"key":"m","code":"KeyM","windowsVirtualKeyCode":77}),
        )?;
    }
    c.evaluate(r#"(async()=>{
      const $=id=>document.getElementById(id), wait=()=>new Promise(r=>setTimeout(r,50));
      for(let i=0;i<100&&!$('clock').textContent.includes('1 mark');i++)await wait();
      if(!$('clock').textContent.includes('1 mark'))throw Error('iframe marker '+$('clock').textContent+' '+$('notice').textContent+' '+$('issues').textContent+' '+document.activeElement.tagName);
      await new Promise(r=>setTimeout(r,600));
      synthetic.getVideoTracks()[0].dispatchEvent(new Event('ended'));
      clearInterval(drawTimer);
      for(let i=0;i<160&&!$('recording').hidden;i++)await wait();
      if(!$('bundle').textContent.includes('Review live'))throw Error('scene save '+$('issues').textContent);
      return true;
    })()"#)?;
    let scene = fs::read_dir(root.join("out/reviews"))?
        .filter_map(Result::ok)
        .map(|d| d.path())
        .find(|p| p != &bundle)
        .unwrap();
    let read =
        |name: &str| -> Result<Value> { Ok(serde_json::from_slice(&fs::read(scene.join(name))?)?) };
    // Force a failed upload and verify the client retries and cancels the session.
    c.evaluate(r#"(async()=>{
      const $=id=>document.getElementById(id), wait=()=>new Promise(r=>setTimeout(r,50));
      const original=window.fetch;
      let attempts=0, cancelled=false;
      window.fetch=async (url,init)=>{
        if(String(url).includes('/chunks/')){ attempts++; throw Error('test upload failure'); }
        if(String(url).endsWith('/cancel'))cancelled=true;
        return original(url,init);
      };
      $('asset').click();
      for(let i=0;i<100&&$('status').textContent==='Loading';i++)await wait();
      $('mic').checked=false;
      $('record').click();
      for(let i=0;i<100&&$('mark').disabled;i++)await wait();
      for(let i=0;i<10;i++)await wait();
      $('stop').click();
      for(let i=0;i<160&&!$('recording').hidden;i++)await wait();
      if(attempts!==2||!cancelled||!$('issues').textContent.includes('test upload failure'))throw Error('upload cleanup');
      return true;
    })()"#)?;
    assert_eq!(fs::read_dir(root.join("out/reviews"))?.count(), 2);
    assert_eq!(read("review.json")?["mode"], "stage");
    assert_eq!(read("markers.json")?["markers"][0]["data"], "M");
    assert_eq!(read("overrides.json")?["active"]["particleCount"], 2000);
    Ok(())
}

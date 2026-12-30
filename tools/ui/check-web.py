"""Offline WebUI integration. Needs Playwright and local Chromium or Edge."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
from urllib.parse import urlparse

from playwright.sync_api import sync_playwright

here = Path(__file__).resolve().parent
app = here.parent.parent
parser = argparse.ArgumentParser()
parser.add_argument("--output", type=Path, required=True)
parser.add_argument("--browser", default=os.environ.get("BROWSER_EXE"))
parser.add_argument("--echo-quick", action="store_true")
parser.add_argument("--echo-before",type=Path,help="Optional previous local echo.html for the same offline fixture.")
parser.add_argument("--quick", action="store_true",help="Check OneChat and local authoring only.")
args = parser.parse_args()
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
matrix = []
startup = {}
pages = []
failures = []
errors = []
presets = [p["id"] for p in json.loads((app/"contracts/ui-presets.v1.json").read_text("utf-8-sig"))["presets"]]
themes = [t["id"] for t in json.loads((app/"themes/registry.json").read_text("utf-8-sig"))["themes"]]


def inspect(page, name, width):
    page.set_viewport_size({"width":width,"height":920 if width>500 else 860})
    page.evaluate("()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>r(true))))")
    geometry = page.evaluate("""()=>{
      const visible=e=>{let r=e.getBoundingClientRect();return r.width>0&&r.height>0};
      const nav=[...document.querySelectorAll('#as-topbar .as-nav-item')];
      const buttons=[...document.querySelectorAll('#as-topbar button, [data-as-layout-panel] button')].filter(visible);
      const out=buttons.filter(e=>{let r=e.getBoundingClientRect();return r.right>innerWidth+1||r.left < -1}).map(e=>e.id||e.dataset.asPreset);
      return {width:document.documentElement.scrollWidth,nav:nav.length,controls:buttons.length,
        clipped:out,preset:document.documentElement.dataset.uiPreset};
    }""")
    if geometry["width"]>width+1:
        geometry["overflow"]=page.evaluate("""()=>[...document.querySelectorAll("body *")].filter(e=>e.getBoundingClientRect().right>innerWidth+2&&e.getBoundingClientRect().width>0&&getComputedStyle(e).visibility!=="hidden").map(e=>[e.id||String(e.className).slice(0,40),Math.round(e.getBoundingClientRect().right)]).slice(-20)""")
    pages.append(dict(page=name,viewport=width,**geometry))
    if geometry["width"]>width+1 or geometry["clipped"] or geometry["nav"]!=7:
        errors.append("geometry:"+name+":"+str(width)+":"+str(geometry))
    page.screenshot(path=str(out/(name+"-"+str(width)+".png")))


def exercise_workbench(page,base):
    page.set_default_timeout(12500)
    def wait(expr):
        page.wait_for_function("()=>("+expr+")")
    def press(selector):
        page.locator(selector).first.click()
    def send(text):
        page.locator("#oc-text").fill(text)
        press("#oc-send")
    def topic(title):
        press("#oc-new")
        page.locator("#oc-body input").fill(title)
        press("#oc-confirm")
        page.wait_for_function("t=>document.querySelector('#oc-title')?.textContent===t",arg=title)
    page.goto(base+"/chat",wait_until="domcontentloaded")
    wait("document.querySelector('#stageSid')?.textContent.includes('s_')||document.querySelector('#stageTitle')?.textContent.includes('展陈')")
    raw="  只分析界面布局和性能，不要改代码。  "
    page.locator("#inp").fill(raw)
    press("#btnWanwo")
    wait("document.querySelector('#inp').value.includes('【万我建议】')")
    press("#btnRevertEnhance")
    assert page.locator("#inp").input_value()==raw
    page.locator("#inp").fill("")
    press("#goOneChat")
    wait("document.querySelector('#oc-log .oc-welcome')&&document.documentElement.dataset.uiPreset&&!document.querySelector('#oc-new').disabled")
    assert page.locator("#oc-link").is_visible()
    inspect(page,"onechat-empty",1440)
    if page.locator("#oc-link").is_visible():
        press("#oc-link")
        page.locator("#oc-body input").fill("展陈方案")
        press("#oc-confirm")
        wait("document.querySelector('#oc-log').textContent.includes('照明')")
        press("#oc-advice")
        wait("!!document.querySelector('#oc-text').value")
        press("#oc-revert")
        assert not page.locator("#oc-text").input_value()
    topic("云南旅行")
    send("云南旅行，第三天住大理。")
    wait("document.querySelector('#oc-log').textContent.includes('丽江')")
    page.locator("#oc-text").fill("保留这份草稿")
    press("#oc-persist")
    page.locator("#oc-rounds").fill("3")
    page.locator("#oc-mins").fill("9")
    topic("云南会议")
    assert not page.locator("#oc-persist").is_checked()
    assert page.locator("#oc-rounds").input_value()=="8"
    send("云南会议资料单独放。")
    wait("document.querySelector('#oc-log').textContent.includes('会议资料单独保存在')")
    assert "大理" not in page.locator("#oc-log").inner_text()
    press("#oc-home")
    wait("document.querySelector('#oc-log').textContent.includes('丽江')")
    page.locator("#oc-text").fill("云南进度")
    wait("document.querySelectorAll('#oc-routing button').length>=3")
    assert page.locator("#oc-orbit button").all_text_contents()[:2] in [["会议","旅行"],["旅行","会议"]]
    inspect(page,"onechat-choose",1440)
    page.locator("#oc-text").fill("请勿把这段发到云南旅行")
    wait("document.querySelector('#oc-routing').innerText.includes('限制了去向')")
    press("#oc-send")
    assert page.locator("#oc-text").input_value()=="请勿把这段发到云南旅行"
    assert "限制了去向" in page.locator("#oc-routing").inner_text()
    page.locator("#oc-text").fill("")
    page.locator(".oc-item").filter(has_text="云南旅行").click()
    assert page.locator("#oc-text").input_value()=="保留这份草稿"
    assert page.locator("#oc-persist").is_checked()
    assert page.locator("#oc-rounds").input_value()=="3"
    assert page.locator("#oc-mins").input_value()=="9"
    page.locator(".oc-item").filter(has_text="云南会议").click()
    page.locator("#oc-text").fill("云南旅行大理行程")
    press("#oc-pick")
    wait("document.querySelector('#oc-body').textContent.includes('大理')")
    assert page.locator("#oc-body input:checked").count()==0
    page.locator("#oc-body select").select_option(label="云南旅行")
    page.locator("#oc-source-search").fill("大理")
    page.locator("#oc-source-search").press("Enter")
    wait("document.querySelector('#oc-body').textContent.includes('按关键词')")
    assert page.locator("#oc-body input:checked").count()==0
    inspect(page,"onechat-quote",1440)
    inspect(page,"onechat-quote",390)
    page.set_viewport_size({"width":1440,"height":920})
    page.locator(".oc-option").filter(has_text="大理").click()
    press("#oc-confirm")
    wait("document.querySelector('#oc-sources').textContent.includes('900')")
    press("#oc-persist")
    send("把会前时间和行程一起核对。")
    wait("!!document.querySelector('#oc-job [data-cmd=accept]')")
    assert "回读" in page.locator("#oc-log").inner_text()
    assert "PERSISTENT_" not in page.locator("#oc-log").inner_text()
    for w in [1440,1024,390]:inspect(page,"onechat-review",w)
    press("#as-nav-toggle")
    assert page.locator("#as-workspaces .as-nav-item:visible").count()==7
    assert page.locator("#as-workspaces [aria-current=page]").evaluate("(a)=>document.activeElement===a")
    inspect(page,"onechat-navigation",390)
    page.keyboard.press("Escape")
    assert not page.locator("#as-workspaces").is_visible()
    assert page.locator("#as-nav-toggle").evaluate("(a)=>document.activeElement===a")
    press("#oc-tabs [data-pane=context]")
    assert "运行中 0 / 3" in page.locator("#oc-load").inner_text()
    inspect(page,"onechat-inspector",390)
    press("#oc-tabs [data-pane=chat]")
    press("#oc-job [data-cmd=accept]")
    press("#oc-confirm")
    wait("document.querySelector('#oc-job').hidden")
    page.set_viewport_size({"width":1440,"height":920})
    page.reload(wait_until="domcontentloaded")
    wait("document.querySelector('#oc-log').textContent.includes('回读')")
    print("OneChat and local advisor actions verified",flush=True)


def echo_checks(page,base):
    page.set_viewport_size({"width":1440,"height":920})
    page.set_default_timeout(16000)
    requests=[]
    def collect(r):
        url=urlparse(r.url)
        if url.path.startswith("/api/"):
            requests.append(url.path)
    page.on("request",collect)
    paths=[("after","/echo")]
    if args.echo_before:
        paths=[("before","/benchmark/echo"),("after","/echo")]
    for key,rel in paths:
        requests.clear()
        page.goto(base+rel,wait_until="domcontentloaded")
        page.wait_for_function("()=>document.querySelector('#as-topbar')&&document.documentElement.dataset.uiPreset==='tide-arc'")
        if key=="after":page.wait_for_selector("#echo-flow [data-step=recall]")
        # Both pages run under the same Chromium/HTTP fixture. Collect the same
        # post-load interval and exclude periodic refresh after the first 4 s.
        page.wait_for_timeout(1200)
        startup[key]=dict(requests=sorted(requests),count=len(requests),
            navigation=page.evaluate("()=>Math.round(performance.getEntriesByType('navigation')[0].domContentLoadedEventEnd)"))
    page.remove_listener("request",collect)
    assert "/api/echo/workspace" in requests
    assert not set(requests).intersection({"/api/ledger/list","/api/index/status","/api/echo/authority-view","/api/echo"})
    inspect(page,"echo",1440)
    def choose(selector):
        page.locator(selector).first.click()
    choose('#echo-flow [data-step=delivery]')
    page.wait_for_selector("#eh-delivery-report .eh-grid")
    assert page.locator("#eh-delivery-report .eh-grid b").first.inner_text()=="3"
    inspect(page,"echo-delivery",1440)
    inspect(page,"echo-delivery",390)
    choose('#echo-flow [data-step=evidence]')
    choose('#echoTabs [data-tab=inheritance]')
    choose('#eh-gap')
    page.wait_for_selector("#eh-evidence-report .eh-grid")
    inspect(page,"echo-evidence",390)
    inspect(page,"echo-evidence",1440)
    choose('#echo-flow [data-step=quality]')
    choose('#echoTabs [data-tab=evolution]')
    choose('#eh-sample')
    page.wait_for_selector("#eh-quality-report .eh-grid")
    assert page.locator("#eh-quality-report .eh-grid b").last.inner_text()=="1"
    choose("#eh-workflow summary")
    page.wait_for_selector("#eh-steps[data-loaded=true]")
    assert page.locator("#eh-steps p b").count()==18
    inspect(page,"echo-evolution",1440)
    choose("#eh-workflow summary")
    choose("#eh-trial summary")
    choose("#eh-demo-trial")
    page.wait_for_selector("#eh-trial-result .eh-grid")
    assert page.locator("#eh-trial-result .eh-grid b").all_text_contents()==["通过","通过","未通过","未继续"]
    page.locator("#eh-trial-result").scroll_into_view_if_needed()
    inspect(page,"echo-trial",1440)
    page.set_viewport_size({"width":390,"height":860})
    page.locator("#eh-trial-result").scroll_into_view_if_needed()
    inspect(page,"echo-trial",390)
    page.locator("#eh-blocks").fill("A,0.15,0\na,0.25,0")
    choose("#eh-inspect-trial")
    page.wait_for_function("()=>document.querySelector('#eh-trial-result').textContent.includes('编号')")
    assert not page.locator("#eh-trial-result .eh-grid").count()
    page.goto(base+"/echo#delivery",wait_until="domcontentloaded")
    page.wait_for_selector("#panel-delivery.active .eh-grid")
    print("ECHO start requests",[(k,v["count"]) for k,v in startup.items()],flush=True)


def run(base):
    with sync_playwright() as p:
        options=dict(headless=True,args=["--disable-background-networking","--no-first-run"])
        if args.browser:
            options["executable_path"]=args.browser
        browser=p.chromium.launch(**options)
        ctx=browser.new_context(viewport={"width":1440,"height":920},reduced_motion="reduce",
                                service_workers="block",accept_downloads=False)
        ctx.route("**/*",lambda r:r.continue_() if (r.request.url.startswith(base+"/") and
            (r.request.method in ["GET","HEAD"] or
            (r.request.method=="POST" and urlparse(r.request.url).path in ["/api/onechat","/api/echo/workspace","/api/composer/enhance","/api/composer/predict"]))) or r.request.url.startswith(("data:","blob:")) else r.abort())
        page=ctx.new_page()
        page.set_default_timeout(50000)
        page.on("pageerror",lambda exc:errors.append(str(exc)[:156]))
        page.on("response",lambda r:failures.append((urlparse(r.url).path,r.status)) if r.status>=400 else None)
        try:
            exercise_workbench(page,base)
        except Exception:
            page.screenshot(path=str(out/"failed.png"))
            print("workbench",page.locator("body").inner_text()[-650:],flush=True)
            raise
        page.set_default_timeout(50000)
        if args.echo_quick:
            page.keyboard.press("Escape")
            page.locator("#as-theme-btn").click()
            page.locator('#as-theme-popover [data-as-preset="tide-arc"]').click()
            echo_checks(page,base)
            browser.close()
            return
        if args.quick:
            browser.close()
            return
        page.goto(base+"/chat",wait_until="domcontentloaded")
        page.wait_for_function("()=>!!(window.asThemeEngine&&document.documentElement.dataset.uiPreset)")
        page.wait_for_function("ids=>ids.every(id=>window.asThemeEngine.list().some(t=>t.id===id))",arg=themes)
        print("theme count",page.evaluate("window.asThemeEngine.list().length"),flush=True)
        page.locator("#inp").fill("草稿 843 · 仅用于隔离界面检查")
        for preset in presets:
            if page.locator("#as-theme-btn").get_attribute("aria-expanded") != "true": page.locator("#as-theme-btn").click()
            choice=page.locator('#as-theme-popover [data-as-preset="'+preset+'"]')
            choice.click()
            page.wait_for_function("p=>document.documentElement.dataset.uiPreset===p",arg=preset)
            page.keyboard.press("Escape")
            assert "843" in page.locator("#inp").input_value()
            rows=page.evaluate("""async ({ids,preset})=>{
              const eng=window.asThemeEngine,root=document.documentElement,out=[];
              for(const id of ids){
                const t=performance.now();
                const res=eng.previewTheme(id,{motionMode:'off'});
                await new Promise(r=>requestAnimationFrame(r));
                const actual=eng.getActive();
                const started=root.dataset.uiPreset;
                const accent=getComputedStyle(root).getPropertyValue('--accent-ice').trim();
                const el=document.querySelector("#btnSend");
                out.push({preset,id,layout:started,theme:actual.activeThemeId,root:root.dataset.theme,
                    blocked:res?.blocked===true,actionVisible:el&&el.getBoundingClientRect().width>0,
                    elapsed:+(performance.now()-t).toFixed(2),accent});
              }
              eng.cancelPreview();
              return out;
            }""",{"ids":themes,"preset":preset})
            matrix.extend(rows)
            print("layout",preset,"loaded",len(rows),"mismatches",sum(1 for r in rows if r['theme']!=r['id']),flush=True)
            page.locator("#inp").fill("")
            for w in [1440,1024,390]: inspect(page,preset,w)
            page.set_viewport_size({"width":1440,"height":920})
            page.locator("#inp").fill("草稿 843 · 仅用于隔离界面检查")
        for name in ["classic","ion-star-tide"]:
            page.keyboard.press("F8")
            assert page.locator("html").get_attribute("data-ui-preset")==name
            assert "843" in page.locator("#inp").input_value()
        page.reload(wait_until="domcontentloaded")
        page.wait_for_function("()=>document.documentElement.dataset.uiPreset==='ion-star-tide'")
        page.goto(base+"/themes",wait_until="domcontentloaded")
        page.wait_for_function("()=>!!document.querySelector('[data-as-layout-panel] [aria-pressed=true]')&&window.asThemeEngine.list().length>=25")
        def layer(name):
            page.locator('.as-appearance-levels [data-as-layer="'+name+'"]').click()
            page.wait_for_function("name=>document.querySelector('[data-appearance-center]').dataset.appearanceLayer===name",arg=name)
        def skin():
            return page.evaluate("""()=>{
               const root=document.documentElement;
               return [root.dataset.uiPreset,root.dataset.theme,root.dataset.colorScheme,root.dataset.motion,
                 ...['--accent-ice','--text-primary','--as-ui-gap','--as-ui-radius','--as-ui-rail','--bg-art-stage'].map(k=>getComputedStyle(root).getPropertyValue(k))];
            }""")
        for i in [1440,390]:inspect(page,"theme-center",i)
        layer("preset")
        for i in [390,1440]:inspect(page,"preset-center",i)
        for preset in presets:
            page.locator('[data-as-layout-panel] [data-as-preset="'+preset+'"]').click()
            for state in ["idle","hover","focus","active","disabled","loading","error","empty"]:
                page.locator('.as-sample-states button[data-key="'+state+'"]').click()
                assert page.locator('.as-sample-grid [data-component]').count()==8
                assert page.locator('.as-sample-grid [data-component=icon-button]').first.get_attribute('aria-label')
                if state in ["disabled","loading"]:
                    assert page.locator('.as-sample-grid button:enabled').count()==0
                if state=="empty":
                    assert page.locator('.as-sample-grid [data-component="meter"]').inner_text()=="暂无读数"
            page.locator('.as-sample-states button[data-key=idle]').click()
            page.locator('.as-sample-grid [data-component=button]').click()
            assert "已触发" in page.locator(".as-component-gallery>p").inner_text()
            page.locator(".as-component-gallery").scroll_into_view_if_needed()
            inspect(page,"components-"+preset,1440)
        page.evaluate("window.scrollTo(0,0)")
        layer("wallpaper")
        page.wait_for_function("()=>document.querySelectorAll('[data-as-wall^=\"agentsoul-ion/\"]').length>=8")
        before=skin()
        wall="agentsoul-ion/gpt4k-celestial-gown"
        page.locator('[data-as-wall="'+wall+'"]').click()
        page.wait_for_function("id=>document.documentElement.dataset.asWallpaper===id",arg=wall)
        assert before==skin()
        assert "gpt4k-celestial-gown" in page.evaluate("getComputedStyle(document.body,'::before').backgroundImage")
        assert not page.locator("#as-wallpapers [disabled]").count()
        for i in [1440,390]:inspect(page,"wallpaper-center",i)
        layer("preset")
        page.locator('[data-as-layout-panel] [data-as-preset="tide-arc"]').click()
        page.wait_for_function("()=>document.documentElement.dataset.uiPreset==='tide-arc'&&!document.documentElement.dataset.asWallpaper")
        page.locator('[data-as-layout-panel] [data-as-preset="ion-star-tide"]').click()
        page.wait_for_function("id=>document.documentElement.dataset.asWallpaper===id",arg=wall)
        layer("wallpaper")
        page.locator('[data-as-wall=""]').click()
        page.wait_for_function("()=>!document.documentElement.dataset.asWallpaper")
        assert before==skin()
        layer("theme")
        page.locator('[data-p3r-action="wallpaper"]').first.click()
        page.wait_for_function("()=>document.documentElement.dataset.asWallpaper?.startsWith('p3r-')")
        assert before==skin()
        layer("preset")
        page.locator('[data-as-layout-panel] [data-as-preset="tide-arc"]').click()
        assert page.locator("html").get_attribute("data-ui-preset")=="tide-arc"
        try:
            echo_checks(page,base)
        except Exception:
            page.screenshot(path=str(out/"failed-echo.png"))
            raise
        browser.close()


with tempfile.TemporaryDirectory(prefix="ags-surface-") as td:
    profile=Path(td)
    if args.echo_before:
        assert args.echo_before.is_file() and args.echo_before.name=="echo.html"
        shutil.copyfile(args.echo_before,profile/"echo-before.html")
    env={k:v for k,v in os.environ.items() if k.upper() in {
        "WINDIR","SYSTEMROOT","PATH","COMSPEC","PATHEXT","PROGRAMFILES","PROGRAMFILES(X86)",
        "OS","SYSTEMDRIVE","PROCESSOR_ARCHITECTURE","NUMBER_OF_PROCESSORS"}}
    env.update(AGENT_SOUL_HOME=td,USERPROFILE=td,HOME=td,TEMP=td,TMP=td,APPDATA=td,LOCALAPPDATA=td,
               AGENT_SOUL_DISABLE_DESKTOP_WATCH="1",AGENT_SOUL_DISABLE_CONTROL_WATCH="1",
               AGENT_SOUL_DISABLE_AGY_WATCH="1",AGENT_SOUL_NO_UPDATE_CHECK="1")
    with (out/"server.log").open("w",encoding="utf8") as log:
        srv=subprocess.Popen([shutil.which("node"),"--no-warnings","--require",str(here/"loopback-only.cjs"),
            str(here/"fixture-server.mjs"),"--workbench"],env=env,stdin=subprocess.PIPE,cwd=profile,stdout=log,
            stderr=log,creationflags=getattr(subprocess,"CREATE_NO_WINDOW",0))
        status=profile/"ready.json"
        try:
            for _ in range(1600):
                if status.exists() and status.stat().st_size:break
                if srv.poll() is not None:raise RuntimeError("fixture server failed")
                time.sleep(.1)
            meta=json.loads(status.read_text())
            assert meta["read"]==200 and meta["untrusted"] in (401,403) and not meta["hasBody"]
            run("http://127.0.0.1:"+str(meta["port"]))
        finally:
            if srv.poll() is None:
                srv.stdin.write(b"close\n")
                srv.stdin.close()
            code=srv.wait(timeout=120)
            done=profile/"ready.json.done"
            receipt=json.loads(done.read_text()) if done.exists() else {}
            calls=receipt.get("calls")
            mismatches=[r for r in matrix if r["layout"]!=r["preset"] or r["id"]!=r["theme"] or
                        r["root"]!=r["theme"] or r["blocked"] or not r["actionVisible"] or not r["accent"]]
            result=dict(themes=len(themes),layouts=len(presets),mismatches=mismatches,scenarios=pages,matrix=matrix,
                        modelCalls=calls,simulatedReplies=receipt.get('fixtureReplies'),echoStartup=startup,errors=errors,failedRequests=sorted(set(failures)))
            (out/"result.json").write_text(json.dumps(result,ensure_ascii=False,indent=2),encoding="utf8")
            print("matrix",len(matrix),"mismatches",len(mismatches),"errors",errors[:5],"http",failures[:5],"calls",calls,flush=True)
    assert code==0 and calls==0
    assert receipt.get("fixtureReplies")==4
    assert (args.quick or args.echo_quick or len(matrix)==len(themes)*len(presets)) and not mismatches and not errors and not failures

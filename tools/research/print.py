"""Print the local HTML without network access. Requires Python Playwright and pypdf."""
from pathlib import Path
import argparse
import hashlib

from playwright.sync_api import sync_playwright
from pypdf import PdfReader

parser = argparse.ArgumentParser()
parser.add_argument('website', type=Path, help='directory containing echo-huanqi.html')
parser.add_argument('--browser', help='path to a Chromium or Edge executable')
args = parser.parse_args()
root = args.website.resolve()
pagefile = root / 'echo-huanqi.html'
dest = root / 'downloads' / 'echo-huanqi-4.4.pdf'
dest.parent.mkdir(exist_ok=True)
preview = dest.with_suffix('.preview.pdf')

with sync_playwright() as runtime:
    browser = runtime.chromium.launch(
        executable_path=args.browser,
        headless=True,
        args=['--disable-background-networking'],
    )
    page = browser.new_page(viewport={'width': 1100, 'height': 1200}, locale='zh-CN')
    page.route('http://**/*', lambda route: route.abort())
    page.route('https://**/*', lambda route: route.abort())
    page.goto(pagefile.as_uri())
    page.emulate_media(media='print')
    page.evaluate('document.fonts.ready')
    page.evaluate('fitPaper()')
    errors = page.evaluate("""() => {
        const bad = [...document.querySelectorAll('.chapter')].filter(p => {
          const bottom = p.querySelector('footer').getBoundingClientRect().top;
          const box = p.querySelector('.pagebody');
          return box.getBoundingClientRect().bottom > bottom - 4 ||
            [...box.querySelectorAll('.eq,.table')].some(e => e.scrollWidth > e.clientWidth+1);
        }).map(p => p.id);
        for(const a of document.querySelectorAll('a[href^="#"]')){
          if(!document.getElementById(a.hash.slice(1)))bad.push(a.hash);
        }
        return bad;
    }""")
    if errors:
        raise RuntimeError(f'check layout or links in {errors}')
    page.pdf(path=str(preview), prefer_css_page_size=True,print_background=True,outline=True,tagged=True)
    browser.close()

with preview.open('rb') as stream:
    report = PdfReader(stream)
    if len(report.pages) != 28:
        raise ValueError(f'Unexpected page count: {len(report.pages)}')
    for page in report.pages:
        for ref in page.get('/Annots', []):
            if str(ref.get_object().get('/A',{}).get('/URI','')).lower().startswith('file:'):
                raise ValueError('local file link in public PDF')
preview.replace(dest)
print(dest.name, hashlib.sha256(dest.read_bytes()).hexdigest())

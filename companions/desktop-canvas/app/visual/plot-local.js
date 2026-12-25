// Offline subset for the version-pinned namespace import in portable chart fragments.
// Loaded in a sandboxed, disposable copy of the fragment only. No network fallback.
(() => {
  const base = window.Plot
  const mount = (host, options) => {
    if (!host) throw Error('missing plot container')
    function update(next) {
      const opt = {...next}
      if (opt.toggleSeries) throw Error('unsupported offline plot option')
      const title = opt.title, subtitle = opt.subtitle
      delete opt.title
      delete opt.subtitle
      const children = []
      for (const [tag, str] of [['h3',title],['div',subtitle]]) {
        if (str == null) continue
        const el = document.createElement(tag)
        el.textContent = String(str)
        el.style.marginBottom = '.45rem'
        children.push(el)
      }
      const plot = base.plot({width:host.clientWidth, ...opt,
        style:{background:'transparent',color:'inherit',fontFamily:'inherit',fontSize:'13px', ...opt.style}})
      children.push(plot)
      host.replaceChildren(...children)
      host.removeAttribute('data-visualize-await-ready')
    }
    update(options)
    return {update, destroy() {host.replaceChildren()}}
  }
  window.CanvasPlot = Object.freeze({...base, mount})
})()

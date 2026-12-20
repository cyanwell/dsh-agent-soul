(() => {
  'use strict';
  const $=id=>document.getElementById(id);
  const mode=$('mode');
  mode.addEventListener('click',()=>{
    document.body.classList.toggle('night');
    mode.textContent=document.body.classList.contains('night')?'浅色':'深色';
  });
  const val=name=>Number($(name).value);
  function update(){
    for(const e of document.querySelectorAll('.lab input'))$(e.id+'-value').value=e.value;
    $('lost').textContent=(100*Math.min(1,Math.max(0,100-val('retain')))).toFixed(0)+'%';
    $('warm').textContent=(100/(1+2**(2-val('needs')))).toFixed(1)+'%';
    $('prob').textContent=(100*(1-.999**val('cycles'))).toFixed(2)+'%';
    const i=val('internal'),m=val('reminded');
    $('benefit').textContent=Math.max(0,m-i)+'% – '+Math.min(100-i,m)+'%';
  }
  for(const e of document.querySelectorAll('.lab input'))e.oninput=update;
  update();
  const nav=document.querySelector('aside');
  const pages=[...document.querySelectorAll('.chapter')];
  let last=-1;
  function read(){
    $('progress').style.width=100*window.scrollY/Math.max(1,document.documentElement.scrollHeight-innerHeight)+'%';
    let visible=pages.findLastIndex(p=>p.getBoundingClientRect().top<innerHeight*.35);
    if(visible===last)return;
    last=visible;
    nav.querySelectorAll('a').forEach((a,i)=>{
      a.classList.toggle('active',visible===i);
      if(i===visible && nav.clientHeight && (a.offsetTop<nav.scrollTop||a.offsetTop+a.offsetHeight>nav.scrollTop+nav.clientHeight))
        nav.scrollTop=a.offsetTop-nav.clientHeight/3;
    });
  }
  window.addEventListener('scroll',read,{passive:true});
  window.addEventListener('resize',read);
  read();
  function fit(){
    for(const page of pages){
      const box=page.querySelector('.pagebody'),copy=page.querySelector('.copy'),footer=page.querySelector('footer');
      copy.style.removeProperty('font-size');
      copy.style.removeProperty('line-height');
      if(!matchMedia('print').matches)continue;
      const available=page.clientHeight-parseFloat(getComputedStyle(page).paddingBottom)-
        (box.offsetTop-page.clientTop)-footer.offsetHeight-16;
      let size=page.classList.contains('bibliography')?16.6:17.0;
      for(;size>12.4;size-=.1){
        copy.style.fontSize=size.toFixed(2)+'px';
        copy.style.lineHeight=size<14.7?'1.65':'1.76';
        if(box.offsetHeight<=available&&[...copy.querySelectorAll('.eq')].every(e=>e.scrollWidth<=e.clientWidth+1)) break;
      }
    }
  }
  window.fitPaper=fit;
  window.addEventListener('beforeprint',fit);
  window.addEventListener('afterprint',()=>pages.forEach(p=>p.querySelector('.copy').removeAttribute('style')));
  document.fonts.ready.then(fit);
})();

'use strict';
const $ = id => document.getElementById(id);
const send = (op, fields={}) => window.openidea.postMessage(JSON.stringify({op,...fields}));
const icons = {
 start:'M19 6v5h-5 M19 11a8 8 0 1 0-2.4 6.9',
 stop:'M5 4h14q1 0 1 1v14q0 1-1 1H5q-1 0-1-1V5q0-1 1-1Z',
 settings:'M9 4l.7-2h4.6l.7 2 2 1 2-.3 2.3 4-1.5 1.6v3.4l1.5 1.6-2.3 4-2-.3-2 1-.7 2H9.7L9 20l-2-1-2 .3-2.3-4 1.5-1.6v-3.4L2.7 8.7l2.3-4L7 5ZM15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 0 1 7 0',
 up:'M12 21V3M5 10l7-7 7 7',down:'M12 3v18M5 14l7 7 7-7',
 wrap:'M2 5h20M2 11h15a4 4 0 0 1 0 8h-5m3-3-3 3 3 3M2 18h5',
 end:'M3 21h18M12 2v15M6 11l6 6 6-6',
 format:'M9 3H7Q5 3 5 5v4q0 3-3 3 3 0 3 3v4q0 2 2 2h2M15 3h2q2 0 2 2v4q0 3 3 3-3 0-3 3v4q0 2-2 2h-2',
 trash:'M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7M14 10v7',
 search:'M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 15l6 6',
 paste:'M8 5H5v16h14V5h-3M9 3h6v4H9ZM9 12h6M9 16h5',
 copy:'M8 8h12v13H8ZM4 16V3h11v2',output:'M3 4h18v16H3ZM15 4v16M15 10h6',
 close:'M5 5l14 14M19 5 5 19'
};
for(const b of document.querySelectorAll('[data-icon]')){
  b.setAttribute('aria-label',b.title);
  const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');
  const p=document.createElementNS(svg.namespaceURI,'path');
  p.setAttribute('d',icons[b.dataset.icon]);
  svg.setAttribute('viewBox','0 0 24 24'); svg.append(p); b.append(svg);
}
for(const mark of document.querySelectorAll('.mark')){
  mark.innerHTML='<svg viewBox="0 0 20 20" aria-hidden="true"><path fill="#101216" d="M2 4l13 2 3 5-4 5-10 1 2-4-5-1 4-3Z"/><path fill="#e14d58" d="M5 3l12 4 1 3-3-1-2 2-1-3Z"/><circle fill="#fff" cx="15" cy="7.5" r=".9"/></svg>';
}
let rows=[], visible=[], current=null, paused=true, follow=true, pretty=false, wrap=true, waiting=false;
let statusTimer;
const viewport=$('console'), log=$('log');
const fmt=new Intl.DateTimeFormat('zh-CN',{hour:'2-digit',minute:'2-digit',second:'2-digit',hour12:false});
function hint(t, warn=false){
  clearTimeout(statusTimer); $('status').classList.toggle('warn',warn);
  $('status').textContent=t;
  statusTimer=setTimeout(()=>{$('status').textContent='';},3000);
}
function metadata(r){
  return '-- '+r.id+' -- '+(r.header || (fmt.format(r.time)+' '+r.run+' ==>'));
}
function createRow(r){
  const el=document.createElement('article');
  el.dataset.id=r.id;
  const head=document.createElement('div'), sql=document.createElement('div');
  head.className='meta';sql.className='statement';
  const text=metadata(r), off=r.mapper ? text.lastIndexOf(r.mapper) : -1;
  // Log contents always enter the DOM as plain text.
  if(off>=0){
    const link=document.createElement('a');
    link.textContent=r.mapper;link.title='跳转到 Mapper';link.tabIndex=0;
    link.onclick=()=>send('jump',{id:r.id});
    link.onkeydown=e=>{if(e.key==='Enter') link.click();};
    head.append(text.slice(0,off),link,text.slice(off+r.mapper.length));
  }else head.textContent=text;
  sql.textContent=pretty?r.pretty:r.sql;
  el.append(head,sql);
  return el;
}
function setFollow(v){
  follow=v; $('follow').setAttribute('aria-pressed',String(v));
  if(v){
    current=visible.at(-1)||null;
    log.querySelector('.focus')?.classList.remove('focus');
    viewport.scrollTop=viewport.scrollHeight;
  }
}
function choose(r,scroll=false){
  if(!r) return;
  current=r;
  log.querySelector('.focus')?.classList.remove('focus');
  const el=log.querySelector('[data-id="'+r.id+'"]');
  el?.classList.add('focus');
  if(scroll){setFollow(false);el?.scrollIntoView({block:'nearest'});}
}
function render(reset=false){
  const q=$('query').value.toLowerCase().trim();
  visible=q?rows.filter(r=>(metadata(r)+' '+r.sql+' '+r.run).toLowerCase().includes(q)):rows;
  const prevScroll=viewport.scrollTop;
  if(reset)log.replaceChildren();
  // Append new records without disturbing an existing mouse selection.
  const start=visible[0]?.id ?? Infinity;
  while(log.firstChild && +log.firstChild.dataset.id<start)log.firstChild.remove();
  const tail=+(log.lastChild?.dataset.id||0);
  const batch=document.createDocumentFragment();
  for(const r of visible)if(r.id>tail)batch.append(createRow(r));
  log.append(batch);
  $('empty').hidden=!!visible.length;
  $('empty').textContent=q?'没有匹配的 SQL':paused?'右键选择「启用 MyBatis Log Plugin」，或点击左侧启动按钮。':'正在监听 Run / Debug，等待 MyBatis 日志…';
  $('count').textContent=visible.length+' / '+rows.length;
  $('state').hidden=!paused;
  $('start').disabled=!paused;
  $('stop').disabled=paused;
  $('toggle').lastElementChild.textContent=(paused?'启用':'停用')+' MyBatis Log Plugin';
  for (const id of ['prev','next','copy','copyOne','copyAll']) $(id).disabled=!visible.length;
  if(follow) setFollow(true);
  else {
    viewport.scrollTop=prevScroll;
    current=visible.find(r=>r.id===current?.id)||visible.at(-1)||null;
    if(reset)choose(current);
  }
}
function move(step){
  const at=visible.indexOf(current);
  const next=Math.min(visible.length-1,Math.max(0,at+step));
  choose(visible[next],true);
}
function copy(all=false){
  const ids=all?visible.map(r=>r.id):current?[current.id]:[];
  if(ids.length)send('copy',{ids,pretty});
}
function closeMenus(){ $('menu').hidden=true; $('options').hidden=true; }
function popup(el,x,y){
  closeMenus();el.hidden=false;
  el.style.left=Math.max(0,Math.min(x,innerWidth-el.offsetWidth-3))+'px';
  el.style.top=Math.max(0,Math.min(y,innerHeight-el.offsetHeight-3))+'px';
}
document.addEventListener('pointerdown',e=>{if(!e.target.closest('#options,#menu,#settings'))closeMenus();});
document.addEventListener('contextmenu',e=>{
  if(e.target.closest('dialog,input,textarea'))return;
  e.preventDefault();
  const n=e.target.closest('article');
  if(n) choose(visible.find(r=>r.id===+n.dataset.id));
  $('jump').disabled=!current?.mapper;
  popup($('menu'),e.clientX,e.clientY);
});
$('menu').onclick=closeMenus;
$('toggle').onclick=()=>send('pause',{value:!paused});
$('start').onclick=()=>send('pause',{value:false});
$('stop').onclick=()=>send('pause',{value:true});
$('jump').onclick=()=>current?.mapper&&send('jump',{id:current.id});
$('clear').onclick=$('clearItem').onclick=()=>send('clear');
$('copy').onclick=$('copyOne').onclick=()=>copy();
$('copyAll').onclick=()=>copy(true);
$('output').onclick=()=>send('output');
$('prev').onclick=()=>move(-1);
$('next').onclick=()=>move(1);
$('wrap').onclick=()=>{
  wrap=!wrap;log.classList.toggle('wrap',wrap);$('wrap').setAttribute('aria-pressed',String(wrap));
  if(follow)setFollow(true);
};
$('pretty').onclick=()=>{pretty=!pretty;$('pretty').setAttribute('aria-pressed',String(pretty));render(true);};
$('follow').onclick=()=>setFollow(!follow);
viewport.onwheel=e=>{if(e.deltaY<0)setFollow(false);};
viewport.onscroll=()=>{if(follow&&viewport.scrollHeight-viewport.clientHeight-viewport.scrollTop>5)setFollow(false);};
log.onclick=e=>{
  const entry=e.target.closest('article');
  if(entry&&!window.getSelection().toString())choose(visible.find(r=>r.id===+entry.dataset.id));
};
$('settings').onclick=()=>{
  if(!$('options').hidden)return closeMenus();
  const b=$('settings').getBoundingClientRect();
  for(const [id,prop] of [['sqlColor','--sql'],['metaColor','--comment']]){
    $(id).value=getComputedStyle(document.documentElement).getPropertyValue(prop).trim();
  }
  popup($('options'),b.right+6,b.top);
};
const theme=document.documentElement.style;
$('sqlColor').oninput=e=>theme.setProperty('--sql',e.target.value);
$('metaColor').oninput=e=>theme.setProperty('--comment',e.target.value);
$('meta').onchange=e=>log.classList.toggle('hide-meta',!e.target.checked);
$('size').onchange=e=>{
  e.target.value=Math.min(28,Math.max(10,+e.target.value||15));
  theme.setProperty('--size',e.target.value+'px');
};
$('reset').onclick=()=>{
  for(const prop of ['--sql','--comment','--size'])theme.removeProperty(prop);
  $('size').value=15;$('meta').checked=true;log.classList.remove('hide-meta');closeMenus();
};
$('find').onclick=()=>{$('findbar').hidden=false;$('query').focus();$('query').select();};
$('closeSearch').onclick=()=>{$('findbar').hidden=true;$('query').value='';render(true);};
$('query').oninput=()=>render(true);
$('paste').onclick=$('pasteItem').onclick=()=>{
  $('error').textContent='';$('dialog').showModal();$('logs').focus();
};
$('cancel').onclick=()=>$('dialog').close();
$('dialog').onclose=()=>{$('logs').value='';waiting=false;};
$('importForm').onsubmit=e=>{
  e.preventDefault();
  const text=$('logs').value;
  if(new TextEncoder().encode(text).length>262144){$('error').textContent='单次请粘贴 256 KiB 以内的日志';return;}
  waiting=true;send('import',{text});
};
document.addEventListener('keydown',e=>{
  if($('dialog').open)return;
  if(e.key==='Escape'){
    if(!$('menu').hidden||!$('options').hidden)closeMenus();
    else if(!$('findbar').hidden)$('closeSearch').click();
  }
  if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='f'){e.preventDefault();$('find').click();}
  if(e.target.closest('input,textarea'))return;
  if(e.key==='F3'){e.preventDefault();move(e.shiftKey?-1:1);}
  if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='c'&&!window.getSelection().toString()){e.preventDefault();copy();}
});
function receive(text){
  const data=JSON.parse(text);
  if(data.kind==='feedback'){
    if(waiting&&data.error){$('error').textContent=data.text;waiting=false;}
    else hint(data.text,data.error);
    return;
  }
  if(data.kind!=='rows')return;
  if(data.imported){
    if(waiting)$('dialog').close();
    $('query').value='';follow=true;
  }
  const next=data.rows[0]?.id;
  if(data.reset)rows=[];
  else if(next!=null&&next!==(rows.at(-1)?.id||0)+1){send('ready');return;}
  rows=rows.filter(r=>r.id>=data.first).concat(data.rows);
  paused=data.paused;
  $('skipped').textContent=data.skipped?'跳过 '+data.skipped+' 条':'';
  render(data.reset);
}
log.classList.add('wrap');
window.openidea.onMessage(receive);
send('ready');
document.addEventListener('visibilitychange',()=>{if(!document.hidden)send('ready');});


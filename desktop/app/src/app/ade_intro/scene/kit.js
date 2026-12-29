let THEME='dark',LANG='zh';
const T=()=>TEXT[LANG],dark=()=>THEME==='dark',logo=id=>LOGO[id][dark()?0:1];
const NS='http://www.w3.org/2000/svg';
const S=(tag,at,parent)=>{const n=document.createElementNS(NS,tag);for(const k in at||{})n.setAttribute(k,at[k]);parent&&parent.appendChild(n);return n};
const bez=(a,b,c,d)=>x=>{if(x<=0)return 0;if(x>=1)return 1;let lo=0,hi=1,t=x;for(let i=0;i<18;i++){const s=1-t,v=3*s*s*t*a+3*s*t*t*c+t*t*t;if(Math.abs(v-x)<1e-4)break;v<x?lo=t:hi=t;t=(lo+hi)/2}const s=1-t;return 3*s*s*t*b+3*s*t*t*d+t*t*t};
const DRAW=bez(.65,0,.25,1),FADE=bez(.25,.1,.25,1),SWAY=bez(.45,0,.55,1);
const ramp=(t,d,u,f=FADE)=>f((t-d)/u),lerp=(a,b,k)=>a+(b-a)*k,mix=(a,b,k)=>a*(b/a)**k;
const cubic=(a,b,c,d)=>`M${a}C${b} ${c} ${d}`,poly=p=>'M'+p.map(q=>q.join(' ')).join('L');
const esc=s=>s.replace(/[&<>"]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]));
const inkBox=document.createElement('canvas').getContext('2d'),wide=(s,z,w=400)=>{inkBox.font=`${w} ${z}px -apple-system,"PingFang SC",sans-serif`;return inkBox.measureText(s).width};

/* ---------- devices: product art (ade_intro/art.rs), standing on 0,0 ---------- */
const at=(l,t)=>({r:(x,y,w,h,r)=>rr(l+x,t+y,w,h,r),c:(x,y,r)=>el(l+x,t+y,r,r),p:q=>poly(q.map(([x,y])=>[l+x,t+y]))});
const DEV=(()=>{const M=at(-50,-114),L=at(-75,-90),P=at(-30,-106),C=at(-55,-114);return{
 mac:{w:80,h:110,b:[0,4],s:[-30,-100,60,46,4],p:[M.r(10,4,80,96,7),M.r(20,14,60,46,4),M.p([[54,78],[78,78]]),M.c(22,80,1.5),M.p([[16,100],[13,114],[87,114],[84,100]])]},
 laptop:{w:130,h:84,b:[0,2],s:[-43,-77,86,52,1.5],p:[L.r(25,6,100,66,4),L.r(32,13,86,52,1.5),L.p([[10,74],[140,74],[132,90],[18,90],[10,74]]),L.p([[64,82],[86,82]])]},
 phone:{w:48,h:102,b:[0],s:[-19,-97,38,92,6],p:[P.r(6,4,48,102,10),P.r(11,9,38,92,6),P.r(24,13,12,4,2)]},
 cloud:{w:100,h:100,b:[0,2],s:[-35,-90,70,48,7],p:['M-30 -100H30A20 20 0 0 1 50 -80V-38C50 -23 37 -12 20 -12H-20C-37 -12 -50 -23 -50 -38V-80A20 20 0 0 1 -30 -100Z',rr(-35,-90,70,48,7),poly([[-18,-12],[-23,0],[23,0],[18,-12]])]},
 cube:{w:94,h:108,b:[0],p:[C.p([[55,6],[102,32],[102,88],[55,114],[8,88],[8,32],[55,6]]),C.p([[8,32],[55,58],[102,32]]),C.p([[55,58],[55,114]]),C.c(80,70,1.8)]},
 slot:{w:80,h:64,b:[],p:[rr(-40,-64,80,64,7),'M0 -42V-22M-10 -32H10']}}})();

/* where everything stands, per picture: [middle, floor, size, opacity] */

const NAMES={claude:'Claude Code',codex:'Codex',antigravity:'Antigravity',cursor:'Cursor',opencode:'OpenCode',copilot:'Copilot',pi:'Pi',hermes:'Hermes'};
const FACE=['#9c616e','#5d7d9c','#618f78','#8c71a8','#9c7c57'];
const avatar=(c,i)=>`<span class="av" style="background:${FACE[i%5]}">${esc(c)}</span>`;

/* ---------- small drawing kit, in window pixels ---------- */
const V=c=>c.startsWith('--')?`var(${c})`:c;
const put=(g,d,c='--i74',o={})=>S('path',{d,class:'s'+(o.dash?' dash':''),stroke:c?V(c):'none',style:o.f?`fill:${V(o.f)}`:''},g);
const bar_=(g,x,y,w,c='--i74')=>put(g,`M${x} ${y}h${Math.max(.01,w)}`,c);
const box=(g,x,y,w,h,r,c='--i74',f)=>put(g,rr(x,y,w,h,r),c,{f});
const say=(g,x,y,str,o={})=>{const t=S('text',{x,y,'font-size':o.s||12,fill:V(o.c||'--tx'),'text-anchor':o.a||'start','font-weight':o.w||400},g);t.textContent=str;return t};
const pic=(g,id,x,y,z)=>S('image',{x,y,width:z,height:z,href:logo(id),preserveAspectRatio:'xMidYMid meet'},g);
const glyph=(g,n,x,y,z,c='--mut')=>{const h=S('g',{transform:`translate(${x} ${y}) scale(${z/24})`,style:`color:${V(c)}`},g);h.innerHTML=ICON[n];const q=h.firstElementChild;q.setAttribute('width',24);q.setAttribute('height',24);return h};
const mark=(g,k,c,x,y,z)=>{const h=S('g',{transform:`translate(${x} ${y}) scale(${z/24})`},g);MARK[k].l.forEach(([d,o])=>S('path',{d,fill:tint(c,dark()),'fill-rule':'evenodd',opacity:o||1},h));return h};
const grp=(g,o)=>S('g',o||{},g),op=(n,v)=>{v=Math.round(v*500)/500;if(n.op_===v)return;n.op_=v;n.style.opacity=v;if(n.ownerSVGElement)n.style.display=v<=0?'none':''};
const doc=(g,x,y,w,h,c='--i138',f)=>{const k=w*.34;return put(g,`M${x+1.5} ${y}H${x+w-k}L${x+w} ${y+k}V${y+h-1.5}a1.5 1.5 0 0 1 -1.5 1.5H${x+1.5}a1.5 1.5 0 0 1 -1.5 -1.5V${y+1.5}a1.5 1.5 0 0 1 1.5 -1.5Z`,c,{f})};
const POINT='M0 0L4.7 14.3L7.4 8.6L13.5 6.5Z';
const pill=(g,x,y,str,o={})=>{const z=o.s||12,p=o.p||9,ico=o.logo||o.icon?z+5:0,w=wide(str,z,o.w||500)+p*2+ico,h=z+11,q=grp(g,{transform:`translate(${x-(o.mid?w/2:0)} ${y-(o.mid?h/2:0)})`});S('path',{d:rr(0,0,w,h,o.r||h/2),fill:V(o.f||'--tray'),stroke:o.line?V(o.line):'none',style:'stroke-width:1'},q);if(o.logo)pic(q,o.logo,p-1,(h-z-2)/2,z+2);if(o.icon)glyph(q,o.icon,p-1,(h-z-1)/2,z+1,o.c||'--tx');say(q,p+ico,h/2+z*.355,str,{s:z,c:o.c||'--tx',w:o.w||500});q.w=w;return q};
const move=(n,x,y)=>n.setAttribute('transform',`translate(${x} ${y})`);
const CLAY='#b8583a',BLUE='#4a7fb5',SAGE='#4f8468';
const ringOf=g=>S('circle',{r:0,class:'s',stroke:'var(--i242)',opacity:0},g);
const ringAt=(n,x,y,k)=>{n.setAttribute('cx',x);n.setAttribute('cy',y);n.setAttribute('r',k>0&&k<1?3+k*14:0);n.setAttribute('opacity',k>0&&k<1?1-k:0)};
/* a tiny PuppyOne window: list on the left, one chat on the right */
const mini=(g,w,h,tall)=>{const L=[];if(!tall){const sw=w*.3;put(g,`M${sw} 0V${h}`,'--i58');for(let i=0;i<3;i++){const y=h*.17+i*h*.17;if(!i)box(g,sw*.12,y-h*.065,sw*.76,h*.13,3,null,'--fillscr');bar_(g,sw*.24,y,sw*[.5,.38,.46][i],'--i138')}
  const x=sw+w*.07,ww=w-x-w*.07;box(g,w-w*.07-ww*.42,h*.1,ww*.42,h*.13,h*.06,null,'--i58');[.8,.62,.72].forEach((f,i)=>L.push([put(g,'M0 0','--i138'),x,h*.38+i*h*.12,ww*f]));box(g,x,h*.78,ww,h*.13,3)}
 else{box(g,w*.45,h*.14,w*.43,h*.07,h*.03,null,'--i58');[.74,.56,.66].forEach((f,i)=>L.push([put(g,'M0 0','--i138'),w*.13,h*.32+i*h*.07,w*f]));box(g,w*.12,h*.83,w*.76,h*.08,3)}
 return t=>L.forEach(([n,x,y,l],i)=>n.setAttribute('d',`M${x} ${y}h${Math.max(.01,l*ramp(t,.2+i*.45,.7,DRAW))}`))};
/* the quote: old price, then the new one */
const sheetWin=(g,x,y,w,o={})=>{const t=T(),z=o.z||10.5,rh=z*1.75,h=22+rh*t.rows.length+8,q=grp(g,{transform:`translate(${x} ${y})`}),out=[];box(q,0,0,w,h,6,'--i138','--canvas');put(q,`M0 22H${w}`,'--i58');glyph(q,'table-2',8,5,12,dark()?'#8dc149':'#5f844a');say(q,25,15,t.sheet,{s:z});
 t.rows.forEach(([n,a,b],i)=>{const yy=22+rh*(i+.5)+4;if(i===3)put(q,`M10 ${yy-rh/2}H${w-10}`,'--i58');const hot=box(q,w*.5,yy-rh/2+1.5,w*.5-6,rh-3,3,null,'--sel');op(hot,0);say(q,10,yy+z*.36,n,{s:z,c:'--mut'});out.push([say(q,w-12,yy+z*.36,a,{s:z,a:'end'}),say(q,w-12,yy+z*.36,b,{s:z,a:'end'}),hot,yy])});
 return{g:q,h,rows:out,set(k){out.forEach(([a,b,hot],i)=>{const v=ramp(k,i*.32,.12);op(a,1-v);op(b,v);op(hot,v*(1-ramp(k,i*.32+.7,.5)))})}}};
const mailWin=(g,x,y,w)=>{const t=T(),q=grp(g,{transform:`translate(${x} ${y})`}),h=104;box(q,0,0,w,h,6,'--i138','--canvas');put(q,`M0 22H${w}`,'--i58');say(q,10,15,t.mailT,{s:10.5});
 say(q,10,40,t.to,{s:10.5,c:'--sub'});say(q,54,40,t.toV,{s:10.5});say(q,10,59,t.att,{s:10.5,c:'--sub'});glyph(q,'table-2',53,49.5,11,dark()?'#8dc149':'#5f844a');say(q,68,59,t.sheet,{s:10.5});
 const a=pill(q,w-10-wide(t.send,10.5,500)-22,h-31,t.send,{s:10.5,p:11,r:6,f:'--solid',c:'--onsolid'}),b=grp(q);glyph(b,'check',w-26-wide(t.sent,10.5),h-27,11,'--ok');say(b,w-12,h-17,t.sent,{s:10.5,a:'end',c:'--mut'});
 return{g:q,h,bx:x+w-10-a.w/2,by:y+h-20,set(k){op(a,1-k);op(b,k)}}};
const chatWin=(g,x,y,w,id,q1,r1)=>{const q=grp(g,{transform:`translate(${x} ${y})`}),h=96;box(q,0,0,w,h,6,'--i138','--canvas');put(q,`M0 22H${w}`,'--i58');pic(q,id,8,5,12);say(q,25,15,NAMES[id],{s:10.5});
 const m=pill(q,w-9-wide(q1,10.5)-18,31,q1,{s:10.5,f:'--bubble',w:400,r:8}),L=[.72,.5].map((f,i)=>[put(q,'M0 0','--i138'),11,66+i*0,w*f]).slice(0,1),e=grp(q);glyph(e,'check',10,71,12,'--ok');say(e,26,81,r1,{s:10.5});
 return{g:q,h,set(k){op(m,ramp(k,0,.25));L.forEach(([n,xx,yy,l])=>{n.setAttribute('d',`M${xx} ${yy}h${Math.max(.01,l*ramp(k,.4,.7,DRAW))}`);op(n,k>.35?1:0)});op(e,ramp(k,1.3,.25))}}};
const elbow=(x0,y0,x1,y1,ym,r=12)=>{if(Math.abs(x1-x0)<1)return`M${x0} ${y0}V${y1}`;const s=Math.sign(x1-x0),v=Math.sign(y1-y0);r=Math.min(r,Math.abs(x1-x0)/2);return`M${x0} ${y0}V${ym-r*v}Q${x0} ${ym} ${x0+r*s} ${ym}H${x1-r*s}Q${x1} ${ym} ${x1} ${ym+r*v}V${y1}`};
const face=(g,x,y,c,i,r=19)=>{const q=grp(g);S('circle',{cx:x,cy:y,r,fill:FACE[i%5]},q);say(q,x,y+r*.33,c,{s:r*.9,a:'middle',w:600,c:'#fff'});return q};
const chatMini=(g,w,h,id)=>{const q=grp(g),z=Math.min(13,h*.17);box(q,w*.42,h*.13,w*.46,h*.16,h*.07,null,'--i58');id&&pic(q,id,w*.12,h*.4-z*.5,z);const L=[.6,.44,.52].map((f,i)=>[put(q,'M0 0','--i138'),w*.12+(i||!id?0:z*1.4),h*(.4+i*.17),w*(f-(i||!id?0:.14))]);return{g:q,set(k){L.forEach(([n,x,y,l],i)=>n.setAttribute('d',`M${x} ${y}h${Math.max(.01,l*ramp(k,.2+i*.4,.6,DRAW))}`))}}};
const sheetMini=(g,w,h)=>{const q=grp(g),x=w*.1,y=h*.14,ww=w*.8,hh=h*.72;box(q,x,y,ww,hh,4,'--i138','--canvas');put(q,`M${x} ${y+hh*.22}H${x+ww}`,'--i58');bar_(q,x+ww*.1,y+hh*.11,ww*.4,'--i154');const hot=box(q,x+ww*.56,y+hh*.5,ww*.36,hh*.19,2,null,'--sel');[.36,.59,.82].forEach((f,i)=>{bar_(q,x+ww*.1,y+hh*f,ww*[.3,.22,.27][i]);bar_(q,x+ww*.62,y+hh*f,ww*.24,'--i138')});return{g:q,hot}};

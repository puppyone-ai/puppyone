/* One take. The camera moves over the net; nothing is ever swapped for another page. */
const M=HERO.mac,LAP=HERO.laptop,PH=HERO.phone,CL=HERO.cloud;
const AT={start:{p:[0,0],f:[590,440],z:7},wide:{p:[0,0],f:[590,232],z:.78},agents:{p:[0,0],f:[392,608],z:12},
 pc:{p:[LAP.x,LAP.y],f:[392,322],z:8.39},duo:{p:[LAP.x,LAP.y],f:[392,222],z:6.1},pair:{p:[LAP.x,LAP.y],f:[392,126],z:3.2},got:{p:[LAP.x,LAP.y],f:[392,318],z:4.95},
 team:{p:[SKY.x,SKY.y],f:[392,386],z:2.5},make:{p:[CL.x,CL.y],f:[392,375],z:5.4},
 dive:{p:[0,M.scr.y+M.scr.h/2],f:[590,380],z:1180/M.scr.w}};
const SPOT={wide:M,start:M,agents:M,dive:M,pc:LAP,duo:LAP,pair:LAP,got:LAP,team:CL,make:CL};
const camOf=a=>({x:a.p[0]-(a.f[0]-590)/a.z,y:a.p[1]-(a.f[1]-380)/a.z,z:a.z});
const PIP={agents:0,computers:1,wait:1,link:1,cloud:2,setup:2};
/* every move: no speed at either end, no corner on the way */
const EASE=t=>{t=Math.max(0,Math.min(1,t))**.88;return t*t*t*(10-15*t+6*t*t)};
const arc=(a,b)=>{const mx=(a[0]+b[0])/2,my=(a[1]+b[1])/2,one=Math.abs(a[0]-b[0])>P*.5&&Math.abs(a[1]-b[1])>P*.5&&Math.abs(a[0]-b[0])<P*3,c=one?[lerp(mx,b[0],.5),lerp(my,a[1],.5)]:[mx,my],o=[];for(let i=0;i<=48;i++){const t=i/48,s=1-t;o.push([s*s*a[0]+2*s*t*c[0]+t*t*b[0],s*s*a[1]+2*s*t*c[1]+t*t*b[1]])}return o};
const pts=(...a)=>a;
/* the team's other three cloud computers, in the same hand as the big ones, with room on the screen */
const MATES=[{n:[-3,0],late:1,h:106,w:104,s:[-46,-100,92,56,3],p:['M-31 0A31 18 0 0 1 31 0Z',rr(-4,-38,8,23,3),rr(-52,-106,104,68,6)]},
 {n:[-2,0],late:3,h:106,w:82,s:[-34,-99,68,50,5],p:[rr(-31,-13,62,13,3),rr(-41,-106,82,95,9),'M8 -31H29']},
 {n:[-3,1],late:0,h:106,w:104,s:[-36,-100,72,50,4],p:['M-45 -34H45L52 0H-52Z','M-37 -23H37M-40 -12H40','M-14 -44H14V-34H-14Z',rr(-43,-106,86,63,6)]}].map(d=>({...d,k:.8,x:d.n[0]*P,y:d.n[1]*P,hx:d.w*.4,hy:d.h*.4}));
const AREA=[...MATES,{x:CL.x,y:CL.y,hx:CL.hx,hy:CL.hy}];
const HOME=[[skyEdge(0,-1),0],[skyEdge(0,1),0],[skyEdge(P,-1),P],[skyEdge(P,1),P]];
/* who goes over to whose computer, and when */
const HOPS=[{who:1,t:3.8,d:1.5,way:[HOME[1],[AREA[0].x+AREA[0].hx+12,0]]},{who:0,t:6.7,d:1.5,way:[HOME[0],[-3*P,0],[-3*P,P-AREA[2].hy-11]]},{who:3,t:9.6,d:1.5,side:1,way:[HOME[3],[-2*P,P],[-2*P,AREA[1].hy+29]]}].map(h=>({...h,W:new Way(h.way,0)}));
const SAID=[[.5,1.6,5.5,6.7],[.9,2.1,11.3,12.5],[1.3,2.6,8.4,9.6],[1.7,3]];

class Film{
 constructor(root,opt={}){
  this.root=root;this.still=!!opt.still;this.res=opt.res||2;this.st=Object.assign(this.fresh(),opt.state);
  this.T=0;this.q=[];this.comets=[];this.tw=-99;this.born={};this.tweens={};this.duo=0;this.sky=0;this.s0=this.s1=this.c0=this.c1=1e9;this.cam=camOf(AT.wide);this.focus=[0,0];this.at='wide';this.routes=[];this.riding=[];
  root.classList.toggle('still',this.still);root.innerHTML='<canvas class="lay" width="'+1180*this.res+'" height="'+760*this.res+'"></canvas>';this.back=root.lastChild.getContext('2d');
  this.svg=S('svg',{class:'board',viewBox:'0 0 1180 760'},root);
  const div=(c,h='')=>{const d=document.createElement('div');d.className=c;d.innerHTML=h;root.appendChild(d);return d};
  this.veil=div('veil');this.hw=div('hw');this.words=div('words');this.pips=div('pips');div('lights','<i></i><i></i><i></i>');
  this.build();
  root.onclick=e=>{const b=e.target.closest('[data-a]');b&&this.act(b.dataset.a,b.dataset.v)};
  root.onkeydown=e=>{if(e.target.tagName==='INPUT'&&e.key==='Enter'){e.stopPropagation();if(e.target.dataset.k==='mail')this.act('add');else e.target.blur()}};
  root.oninput=e=>{if(e.target.dataset.k==='name')this.st.form.name=e.target.value};
  if(opt.from)this.jump(opt.from);
  if(this.st.step==='open'&&!opt.from)this.intro();else if(!opt.hold)this.go(this.st.step,1);
  if(!this.still){let last=performance.now();const loop=()=>{if(this.dead)return;const n=performance.now();this.frame(this.T+Math.min(.1,(n-last)/1000)*(opt.speed||1));last=n;requestAnimationFrame(loop)};loop()}
 }
 fresh(){return{step:'open',agents:[['claude','ready'],['codex','ready'],['antigravity','ready'],['cursor','signin']],more:['opencode','copilot','pi','hermes'],signed:false,other:false,cloud:null,from:'link',form:{k:'imacg3',c:'5c8a8a',name:'Bondi',ppl:[]}}}
 later(s,f){this.q.push({t:this.T+s,f})}
 on(h){return h===M?1:h===LAP?(this.st.other?1:0):h===CL?(this.st.cloud?1:0):0}

 /* ---------- camera ---------- */
 px(p){const c=this.cam;return[(p[0]-c.x)*c.z+590,(p[1]-c.y)*c.z+380]}
 jump(k){this.cam=camOf(AT[k]);this.focus=[...AT[k].p];this.at=k;this.fl=null;this.landed=this.T;this.vel=[0,0,0]}
 fly(k,o={}){const b=AT[k],a=[...this.focus],way=new Way(arc(a,b.p)),Z=smoothZoom(1180/this.cam.z,1180/b.z,way.len,o.q);
  const fa=this.px(a),v=this.vel||[0,0,0];this.fl={k,b,way,Z,fa,t0:this.fl?this.lt??this.T:this.T,v:[v[0]-(fa[0]-590)*v[2],v[1]-(fa[1]-380)*v[2],v[2]],dur:o.dur||Math.max(1.5,Math.min(3.3,1+.56*Z.S)),ease:EASE};this.at=k;return this.fl.dur}
 light(p,dur,o={}){const way=new Way(p),t0=this.T+(o.wait||0);this.comets.push({way,u:t=>t<t0||t>t0+dur+.25?null:(o.ease||SWAY)(Math.min(1,(t-t0)/dur)),fade:t=>Math.min(1,(t-t0)/.15)*(1-ramp(t,t0+dur,.25)),end:t0+dur+.3})}
 look(){const f=this.fl,was=this.cam,t=this.T,dt=t-(this.lt??t);this.lt=t;
  if(f){const k=Math.min(1,(t-f.t0)/f.dur),e=f.ease(k),[u,w]=f.Z.at(e);let z=1180/w;const c=f.way.at(u),mx=lerp(f.fa[0],f.b.f[0],e),my=lerp(f.fa[1],f.b.f[1],e);
   // a move that starts in the middle of another one keeps the speed it had, and lets it go gently
   const L=Math.min(1.4,f.dur*.85),h=t-f.t0,g=h<L?h*(1-h/L)**2:0;z*=Math.exp(f.v[2]*g);this.focus=c;this.cam={x:c[0]-(mx-590)/z+f.v[0]*g/z,y:c[1]-(my-380)/z+f.v[1]*g/z,z};this.k=k;if(k>=1){this.fl=null;this.landed=t;this.cam=camOf(f.b);this.focus=[...f.b.p]}}
  else if(AT[this.at].z>2&&this.at!=='dive'&&this.at!=='start'){const s=t-this.landed,a=Math.min(1,s/3)**2,b=camOf(AT[this.at]);this.k=1;this.cam={x:b.x+a*5*Math.sin(s*.42)/b.z,y:b.y+a*3.5*Math.sin(s*.31)/b.z,z:b.z*(1+a*.006*Math.sin(s*.27))}}
  if(dt>1e-4){const z=Math.sqrt(was.z*this.cam.z);this.vel=[(this.cam.x-was.x)*z/dt,(this.cam.y-was.y)*z/dt,Math.log(this.cam.z/was.z)/dt]}}

 /* ---------- drawing ---------- */
 lens(g,k){this.lenses.push([g,k]);return g}
 pin(x,y,p=this.w){const g=grp(p,{style:'--sw:1.25;--d1:3;--d2:5'});this.pins.push([g,x,y]);g.at=(X,Y)=>{const q=this.pins.find(q=>q[0]===g);q[1]=X;q[2]=Y};return g}
 build(){
  const svg=this.svg,t=T();svg.innerHTML='';this.lenses=[];this.pins=[];const id='f'+(this.id=(Film.n=(Film.n||0)+1)),defs=S('defs',{},svg),w=this.w=grp(svg);
  const hero=this.hero={};for(const k of['cloud','phone','laptop','mac']){const h=HERO[k],d=DEV[k],o=hero[k]={},g=o.g=this.lens(grp(w,{transform:`translate(${h.x} ${h.floor}) scale(${h.s})`}),h.s),[x,y,ww,hh,r]=d.s;
   o.clip=S('path',{d:rr(x,y,ww,hh,r)},S('clipPath',{id:`${id}${k}`},defs));o.back=grp(g,{fill:'var(--canvas)'});d.b.forEach(i=>S('path',{d:d.p[i]},o.back));o.scr=grp(g,{'clip-path':`url(#${id}${k})`});
   o.solid=grp(g);o.p=d.p.map(q=>put(o.solid,q,'--i207'));o.ghost=grp(g);d.p.slice(0,k==='laptop'?3:2).forEach(q=>put(o.ghost,q,'--i74',{dash:1}));
   // pixel paper inside each screen, at the size it is read
   o.paper=(z,q=1)=>{const e=this.lens(grp(o.scr,{transform:`translate(${x} ${y}) scale(${q/(z*h.s)})`}),q/z);e.w=ww*h.s*z/q;e.h=hh*h.s*z/q;return e}}
  // the cloud computer once it has a look of its own
  const pk=this.pick=this.lens(grp(w,{transform:`translate(${CL.x} ${CL.y}) scale(4) translate(-12 -12)`}),4);op(pk,0);
  // names
  this.names={};[['mac',t.mac],['laptop','ThinkPad'],['phone',t.ph],['cloud',t.cloudpc]].forEach(([k,s])=>{const h=HERO[k],g=this.pin(h.x,h.floor),c=k==='cloud';if(c)glyph(g,'cloud',14,11.5,17,'--mut');const n=say(g,c?37:15,25,s,{s:13,c:'--mut'});this.names[k]={g,n}});
  this.nl=-1;this.td=-1;this.buildAgents();this.buildLaptop();this.buildPhone();this.buildTeam();this.turn(this.duo||0);
  // the sentence that travels
  const a=t.sA,b=this.bubble=this.pin(0,0),txt=a.at+' '+a.q,bw=wide(a.at,13.5,500)+wide(' '+a.q,13.5)+58;const bb=grp(b,{transform:`translate(${-bw/2} -18)`});S('path',{d:rr(0,0,bw,36,12),fill:'var(--bubble)',stroke:'var(--i74)','stroke-width':1},bb);pic(bb,'claude',13,9.5,17);const tx=say(bb,39,22.8,'',{s:13.5});const s1=S('tspan',{fill:'var(--acc)','font-weight':500},tx);s1.textContent=a.at;S('tspan',{},tx).textContent=' '+a.q;b.inner=bb;b.bw=bw;
  // words on the board, and the app inside the Mac
  this.hw.innerHTML=`<div class="sign" style="transform:scale(${1/AT.wide.z})"><div class="brand"><img src="${LOGO.puppy[dark()?0:1]}" alt=""><b>PuppyOne</b></div><div class="big">${t.oT}</div><div class="go"><button class="btn solid start" data-a="next">${t.start}</button></div></div><div class="app"></div>`;
  [this.brandEl,this.lineEl,this.goEl]=this.hw.firstChild.children;this.app=this.hw.lastChild;this.app.style.transform=`translate(${M.scr.x}px,${M.scr.y}px) scale(${M.scr.w/1180})`;this.appKey='';this.ru=0;
  this.shapeUp();
 }
 buildAgents(){this.nl=-1; // logos plugged into the Mac, and the one window on its screen
  const t=T(),s=this.st,o=this.hero.mac;this.ag&&this.ag.nodes.forEach(n=>n.remove());this.lenses=this.lenses.filter(l=>l[0].isConnected);this.pins=this.pins.filter(l=>l[0].isConnected);
  const pg=o.paper(12),top=this.pin(0,M.y-M.hy);const W=pg.w,H=pg.h,sw=LANG==='zh'?188:206,all=['claude','codex','antigravity'],list=(s.first?[...all.map(id=>s.agents.find(a=>a[0]===id)||[id,'none']),...s.agents.filter(a=>!all.includes(a[0]))]:s.agents).slice(0,7),n=s.agents.length;
  S('path',{d:rr(0,0,W,H,0),fill:'var(--canvas)'},pg);[0,1,2].forEach(i=>S('circle',{cx:20+i*12,cy:18,r:3.4,fill:'var(--i58)'},pg));put(pg,`M${sw} 0V${H}`,'--i58');
  const kind=(id,i)=>({claude:'doing',codex:'done',antigravity:'need'})[id]||['doing','done'][i%2];
  const rows=list.map(([id,st],i)=>{const q=grp(pg),y=36+i*43,ok=st==='ready',k=kind(id,i),hot=box(q,8,y,sw-16,39,7,null,'--sel');op(hot,0);op(pic(q,id,17,y+11,17),ok?1:.42);say(q,43,y+16.5,ok?t.job[id]:NAMES[id],{s:12.5,c:ok?'--tx':'--mut'});
   say(q,43,y+31,ok?`${NAMES[id]} · ${t[k]}`:st==='none'?t.noinst:st==='signin'?t.notyet:st==='installed'||st==='unavailable'?t[st]:st==='signing'?t.signing:t.installing,{s:10.5,c:'--sub'});const ex=sw-23,ey=y+19.5;let spin;
   if(ok&&k==='doing')spin=put(q,`M${ex} ${ey-5}A5 5 0 1 1 ${ex-5} ${ey}`,'--i154');else if(ok&&k==='done')glyph(q,'check',ex-6.5,ey-6.5,13,'--ok');else if(ok)S('circle',{cx:ex,cy:ey,r:3.6,fill:'var(--acc)'},q);return{q,hot,spin,ex,ey,id,ok,k}});
  const live=rows.filter(r=>r.ok),mx=sw,mw=W-sw,views=live.map(r=>{const q=grp(pg),v={q,r};pic(q,r.id,mx+16,12,15);say(q,mx+39,24,t.job[r.id],{s:12.5,w:500});const ask=t.jobQ[r.id]||t.job[r.id];pill(q,W-14-wide(ask,12.5)-24,52,ask,{s:12.5,p:12,r:11,f:'--bubble',w:400});
   const R=t.jobR[r.id],y=112;v.L=R?[]:[.78,.9,.66].map((f,i)=>[put(q,'M0 0','--i138'),y-4+i*19,(mw-40)*f]);if(R){v.a=say(q,mx+16,y,R[0],{s:12.5});const b=v.b=grp(q);if(r.k==='doing'){const ex=mx+22,ey=y+22;v.spin=put(b,`M${ex} ${ey-5}A5 5 0 1 1 ${ex-5} ${ey}`,'--i154');v.at=[ex,ey];say(b,mx+36,y+26.3,R[1],{s:12,c:'--mut'})}
    if(r.k==='done'){glyph(b,'table-2',mx+16,y+14.5,15,dark()?'#8dc149':'#5f844a');say(b,mx+37,y+26.3,R[1],{s:12,c:'--mut'})}if(r.k==='need'){const a=pill(b,mx+16,y+14,R[1],{s:12,p:12,r:7,f:'--solid',c:'--onsolid'});pill(b,mx+23+a.w,y+14,R[2],{s:12,p:12,r:7,f:'--canvas',line:'--i74'})}}
   box(q,mx+16,H-52,mw-32,38,8,'--i74');pic(q,r.id,mx+27,H-40.5,15);say(q,mx+49,H-28.7,NAMES[r.id],{s:12,c:'--mut'});return v});
  put(pg,`M${mx} 38H${W}`,'--i58');if(!live.length)box(pg,mx+16,H-52,mw-32,38,8,'--i74');
  const plugs=s.agents.map(([id,st],i)=>{const g=grp(top),live=st==='ready',wire=put(g,'M0 0',live?'--i154':'--i74',{dash:!live}),dot=live?S('circle',{r:2.4,fill:'var(--i242)'},g):null,im=pic(g,id,-20,-20,40);this.born[id]??=this.T+i*.12;return{id,g,wire,dot,im,live,i,o:i-(n-1)/2}});
  this.ag={lx:mx+16,nodes:[pg,top],pg,top,rows,live,views,plugs,n}}
 /* the ThinkPad's desktop. Drawn once on its own screen and once on the phone, always at the same moment */
 desk(g){const t=T();S('path',{d:rr(0,0,298,180,0),fill:'var(--canvas)'},g);const sheet=sheetWin(g,12,10,172),mail=mailWin(g,118,38,168),chat=chatWin(g,82,72,204,'codex',t.cx,t.cxR),ring=ringOf(g),MX=118,MY=38;
  return{at:u=>{ // where the agent's pointer is, where yours is, and how far the window has been dragged
    const walk=w=>{let p=[w[0][1],w[0][2]];for(let i=0;i<w.length-1;i++){const[a,x,y]=w[i],[b,X,Y]=w[i+1];if(u>=a){const k=ramp(u,a,b-a,SWAY);p=[lerp(x,X,k),lerp(y,Y,k)]}}return p},pull=ramp(u,9.3,1.3,SWAY);
    return{pull,cc:walk([[0,250,160],[1.4,178,40],[2.1,178,40],[3.2,178,94],[4.2,178,94],[5.2,104,150],[5.8,104,150],[7,mail.bx,mail.by],[8.2,mail.bx,mail.by],[11.4,250,160],[12.2,250,128],[99,250,128]]),me:[lerp(196,206,pull),lerp(50,128,pull)]}},
   set(u,on){const p=this.at(u),vis=(q,a)=>op(q.g,on*(u<0?0:ramp(u,a,.35)));vis(sheet,.15);sheet.set(u-1.8);vis(mail,4.4);mail.g.setAttribute('transform',`translate(${MX+10*p.pull} ${MY+78*p.pull})`);mail.set(ramp(u,7.35,.15));ringAt(ring,mail.bx,mail.by,(u-7.1)/.6);vis(chat,11.8);chat.set(u-12.3)}}}
 buildLaptop(){const t=T(),g=this.lapUI=this.hero.laptop.paper(8.39,1.5);this.lq=1.5/8.39;this.deskL=this.desk(g);
  const q=this.lapLogo=grp(this.hero.laptop.scr);pic(q,'claude',-11,-62,22);
  const tag=(str,f)=>{const p=this.pin(0,0);S('path',{d:POINT,fill:f,stroke:'var(--canvas)','stroke-width':1.2,'stroke-linejoin':'round',transform:'scale(1.25)'},p);const R=pill(p,12,18,str,{s:12.5,f,c:'#fff',p:9,r:8,w:500}),L=pill(p,-3-R.w,18,str,{s:12.5,f,c:'#fff',p:9,r:8,w:500});p.flip=v=>{op(L,v?1:0);op(R,v?0:1)};p.flip(0);op(p,0);return p};
  this.hands=t.act.map(a=>tag('Claude Code · '+a,CLAY));this.you=tag(t.you,BLUE)}
 lapXY(x,y){return[LAP.scr.x+x*this.lq,LAP.scr.y+y*this.lq]}
 /* the phone slides up the line to the ThinkPad and turns on its side; what it shows stays upright */
 buildPhone(){const o=this.hero.phone,t=T();S('path',{d:rr(-19,-97,38,92,6),fill:'var(--canvas)'},o.scr);const m=this.mir=grp(o.scr);this.mirL=[m,1];this.lenses.push(this.mirL);this.deskP=this.desk(m);box(m,0,0,298,180,3,'--i74');
  const cur=f=>S('path',{d:POINT,fill:f,stroke:'var(--canvas)','stroke-width':1.6,'stroke-linejoin':'round'},m);this.curC=cur(CLAY);this.curM=cur(BLUE);
  o.back.style.stroke='var(--canvas)';o.back.style.strokeWidth='calc(var(--sw)*9)';this.phL=this.lenses.find(l=>l[0]===o.g);
  this.sync=this.lens(grp(this.w),1);this.syncW=put(this.sync,'M0 0','--i242');this.syncD=[0,1,2,3].map(()=>S('circle',{r:.5,fill:'var(--i242)'},this.sync));
  const p=this.finger=this.pin(0,0);S('circle',{r:12,fill:BLUE,opacity:.38},p);S('circle',{r:12,class:'s',stroke:BLUE},p);this.fingR=ringOf(p);pill(p,20,-12,t.youPh,{s:12.5,f:BLUE,c:'#fff',p:9,r:8,w:500});op(p,0)}
 turn(d){if(this.td===d)return;this.td=d;const k=EASE(d),ps=lerp(PH.s,.62,k),X=PH.x,Y=lerp(PH.y,LAP.y+LAP.hy+31,k),ms=lerp(38/298,38/180,k),o=this.hero.phone;o.g.setAttribute('transform',`translate(${X} ${Y}) rotate(${-90*k}) scale(${ps}) translate(0 51)`);this.mir.setAttribute('transform',`translate(0 -51) rotate(${90*k}) scale(${ms}) translate(-149 -90)`);
  this.phL[1]=ps;this.mirL[1]=ps*ms;this.nl=-1;this.ph={X,Y,u:ps*ms,top:Y-lerp(51,24,k)*ps,low:Y+lerp(51,24,k)*ps};this.names.phone.g.at(X,this.ph.low)}
 buildTeam(){const t=T(),z=2.5;this.crew=grp(this.w);this.folk=[];
  const cell=(par,W,H,[name,id,a1,b1,a2,b2],who,late)=>{S('path',{d:rr(0,0,W,H,0),fill:'var(--canvas)'},par);const roll=grp(par),my=(i,q,y)=>{const b=grp(roll),w=wide(q,11)+16;pill(b,W-8-w,y,q,{s:11,p:8,r:8,f:'--bubble',w:400});face(b,W-8-w-12,y+10.7,t.ini[i],i,8);return b},an=(q,y)=>{const b=grp(roll);say(b,10,y,q,{s:11.5});return b};
   const m=[my(who,a1,30),an(b1,68)];if(a2)m.push(my(late,a2,77),an(b2,115));S('path',{d:rr(0,0,W,23,0),fill:'var(--canvas)'},par);pic(par,id,9,5,13);say(par,27,15.6,name,{s:11.5,w:500});put(par,`M0 23H${W}`,'--i58');const spin=put(par,`M${W-13} 6.8A4.7 4.7 0 1 1 ${W-17.7} 11.5`,'--i154'),tick=glyph(par,'check',W-19,5.5,12,'--ok');return{m,roll,spin,tick,cx:W-13}};
  this.cells=[];this.mates=grp(this.w);
  MATES.forEach((d,i)=>{const g=this.lens(grp(this.mates,{transform:`translate(${d.x} ${d.y+d.h*d.k/2}) scale(${d.k})`}),d.k),[x,y,w,h,r]=d.s,id='c'+Film.n+i;S('path',{d:rr(...d.s)},S('clipPath',{id},this.svg.firstChild));d.p.forEach(q=>put(g,q,'--i207',{f:'--canvas'}));const c=grp(g,{'clip-path':`url(#${id})`}),e=this.lens(grp(c,{transform:`translate(${x} ${y}) scale(${1/(z*d.k)})`}),1/z);this.cells.push(cell(e,w*d.k*z,h*d.k*z,t.team[i],i,d.late));put(g,rr(...d.s),'--i207')});
  const g=this.teamUI=this.hero.cloud.paper(z);this.cells.push(cell(g,g.w,g.h,t.team[3],3));
  this.cloudLogo=grp(this.hero.cloud.scr);pic(this.cloudLogo,'codex',-11,-77,22);
  // names under the computers, and what this all is
  this.tags=[...MATES.map((d,i)=>[d.x,d.y+d.h*d.k/2,t.team[i][0]]),[CL.x,CL.floor,t.team[3][0]]].map(([x,y,s])=>{const g=this.pin(x,y);say(g,15,24,s,{s:13,c:'--mut'});return g});
  const tab=this.tab=this.pin(SKY.x,SKY.y+SKY.base),tw=wide(t.teampc,13,500)+46;S('path',{d:rr(-tw/2,-14,tw,28,14),fill:'var(--canvas)',stroke:'var(--i154)','stroke-width':1},tab);glyph(tab,'cloud',-tw/2+12,-8.5,17,'--tx');say(tab,-tw/2+34,4.6,t.teampc,{s:13,w:500});
  // the people, each standing where a line enters the cloud
  this.staff=HOME.map((h,i)=>{const l=this.lens(grp(this.crew),1),w=put(l,'M0 0','--i207'),g=this.pin(h[0],h[1]);S('circle',{r:19,fill:'var(--canvas)'},g);face(g,0,0,t.ini[i],i,16);const under=say(g,0,34,t.names[i],{s:12.5,a:'middle',c:'--mut'}),side=say(g,24,4.5,t.names[i],{s:12.5,c:'--mut'});[under,side].forEach(n=>n.setAttribute('style','paint-order:stroke;stroke:var(--canvas);stroke-width:7;stroke-linejoin:round'));return{g,w,under,side}})}
 people(){ // who may use the computer being made
  const t=T(),s=this.st,all=[t.me,...s.form.ppl.map(m=>m[0].toUpperCase())],k=all.join()+LANG+THEME;if(this.crewKey===k)return;this.nl=-1;this.crewKey=k;this.folk.forEach(f=>{f.g.remove();f.l.remove()});
  this.pins=this.pins.filter(l=>l[0].isConnected);this.lenses=this.lenses.filter(l=>l[0].isConnected);const spot=[[-1,-.24],[1,-.24],[-1,.36],[1,.36]];
  this.folk=all.slice(0,4).map((c,i)=>{const[a,b]=spot[i],x=CL.x+a*53,y=CL.y+b*39,l=this.lens(grp(this.crew),1),w=put(l,`M${x-a*3.6} ${y}H${CL.x+a*41.6}`,'--i154'),g=this.pin(x,y);face(g,0,0,c,i,20);return{g,l,w,i}})}
 shapeUp(){const f=this.st.step==='setup'?this.st.form:this.st.cloud||this.st.form,k=f.k+f.c+THEME,g=this.pick;if(g.key===k&&g.childNodes.length)return;g.key=k;g.innerHTML='';MARK[f.k].l.forEach(([d])=>S('path',{d,fill:'var(--canvas)'},g));MARK[f.k].l.forEach(([d])=>S('path',{d,class:'s',stroke:tint(f.c,dark()),style:'fill:var(--canvas);fill-rule:evenodd'},g))}

 /* ---------- words that fly with the board ---------- */
 write(step,k){if(this.col){this.old&&this.old.el.remove();this.old={el:this.col.el,d:{...this.cam},t0:this.T}}this.col=null;
  if(!(step in PIP))return;const el=document.createElement('div');el.className='leaf';el.innerHTML=`<div class="col"><div>${this['col_'+step]()}</div></div>`;this.words.appendChild(el);this.col={el,d:camOf(AT[k]),pinned:false}}
 rewrite(){if(this.col)this.col.el.firstChild.firstChild.innerHTML=this['col_'+this.st.step]()}
 place(el,d){const c=this.cam,s=c.z/d.z;el.style.transform=`translate(${590-590*s+(d.x-c.x)*c.z}px,${380-380*s+(d.y-c.y)*c.z}px) scale(${s})`}

 /* ---------- the story ---------- */
 intro(){this.st.agents.forEach(([id],i)=>this.born[id]=1.05+i*.13);this.jump('start');this.st.step='open';this.tw=1.6;this.later(1.3,()=>this.fly('wide',{dur:3.7}));const c=[M.x,M.y];
  this.light(pts(c,[LAP.x,0],[LAP.x,LAP.y]),1.15,{wait:1.62});this.light(pts(c,[CL.x,0],[CL.x,CL.y]),1.15,{wait:1.7});this.light(pts(c,[0,-P]),.45,{wait:1.6})}
 go(step,first){const s=this.st,was=s.step,near=this.cam.z>5&&this.at==='agents';this.q=[];s.step=step;this.t0=this.T;this.s0=this.s1=1e9;if(!(step==='wait'&&s.from==='setup'))this.c0=this.c1=1e9;this.docked=0;const spot=SPOT[this.at];if(this.tw>-50)this.tw=Math.min(this.tw,this.T-1);
  this.people();this.shapeUp();const at={open:'wide',agents:'agents',computers:'pc',wait:s.from==='setup'?'team':'pair',link:s.other?'got':'pair',cloud:'team',setup:'make',recap:'wide',home:'dive'}[step];
  this.write(step,at);this.pipsUp();this.onstep&&this.onstep();
  const trail=d=>{const b=SPOT[at];if(step!=='recap'&&b!==spot)this.light(between([spot.x,spot.y],[b.x,b.y]),d*.72,{wait:d*.1})};
  const run=o=>{const d=this.fly(at,o);trail(d);return d};
  if(step==='open')run();
  else if(step==='agents'){const d=run();this.a0=this.T+d*.75}
  else if(step==='computers'){this.bub=this.T;const wait=near?.55:0,ride=()=>{const d=run({dur:2.9});this.ride=[this.T,d];this.later(d*.8,()=>{this.s0=this.T});this.later(d-.02,()=>{this.docked=1});this.later(d*.8+4.3,()=>{this.s1=this.T;this.fly('duo',{dur:1.9})})};wait?this.later(wait,ride):ride()}
  else if(step==='wait'){const d=run();if(PREVIEW)this.later(d+1.3,()=>{s.signed=true;this.go(s.from)})}
  else if(step==='link'){const d=run();if(PREVIEW&&!s.other)this.later(d+3.6,()=>{this.light(pts([0,0],[LAP.x,0],[LAP.x,LAP.y+LAP.hy]),1.1);this.later(.95,()=>{s.other=true;this.ink=this.T;this.rewrite();this.pipsUp();this.fly('got')})})}
  else if(step==='cloud'){const d=run();this.c0=this.c1=this.T+d*.62;this.later(d*.62,()=>this.shift())}
  else if(step==='setup')run();
  else if(step==='recap'){const d=run();if(s.other)this.light(pts([LAP.x,LAP.y],[LAP.x,0],[0,0]),.8,{wait:d-.35});if(s.cloud)this.light(pts([CL.x,CL.y],[CL.x,0],[0,0]),.8,{wait:d-.35});
   this.later(d+(s.other||s.cloud?.75:.35),()=>{const e=this.fly('dive',{dur:2.7,q:1});this.dv=[this.T,e];this.later(e,()=>{s.step='home';this.onstep&&this.onstep()})})}
  else if(step==='home'){this.jump('dive');this.dv=[this.T-9,1]}
 }
 shift(){ // one round of the team's day: three people go over to someone else's computer, then everyone is back at their own
  this.c0=this.T;for(const h of HOPS)this.light(h.way,h.d*.96,{wait:h.t});this.later(16,()=>this.shift())}
 act(a,v){const s=this.st,step=s.step;
  if(a==='next'){const n={open:'agents',agents:'computers',link:'cloud'}[step];if(n==='computers'&&s.signed)return this.go('link');this.go(n||'recap')}
  else if(a==='later')this.go(step==='computers'?'cloud':'recap');
  else if(a==='back')this.go({agents:'open',computers:'agents',link:'agents',cloud:s.signed?'link':'computers',wait:s.from==='link'?'computers':'cloud',setup:'cloud'}[step]||step);
  else if(a==='pip')this.go(['agents',s.signed?'link':'computers','cloud'][v]);
  else if(a==='sign'){s.from=step==='cloud'?'setup':'link';this.go('wait')}
  else if(a==='new')this.go('setup');
  else if(a==='create'){s.cloud={...s.form};this.go('recap')}
  else if(a==='agent'){const g=s.agents.find(x=>x[0]===v),was=g[1];g[1]=was==='signin'?'signing':'installing';this.soft();this.later(1.5,()=>{g[1]='ready';this.soft()})}
  else if(a==='get'){s.more=s.more.filter(x=>x!==v);const g=[v,'installing'];s.agents.push(g);this.soft();this.later(1.7,()=>{g[1]='ready';this.soft()})}
  else if(a==='copy'){this.copied=true;this.rewrite();this.later(1.6,()=>{this.copied=false;this.rewrite()})}
  else if(a==='shape'){const i=PICKS.indexOf(s.form.k),k=PICKS[(i+ +v+PICKS.length)%PICKS.length];if(MARK[s.form.k].n===s.form.name)s.form.name=MARK[k].n;s.form.k=k;this.shapeUp();this.rewrite()}
  else if(a==='color'){s.form.c=v;this.shapeUp();this.rewrite()}
  else if(a==='add'){const q='[data-k=mail]',i=this.col.el.querySelector(q),m=(i.value||'').trim();if(/^\S+@\S+$/.test(m)&&s.form.ppl.length<3){s.form.ppl.push(m);this.people();this.rewrite();this.col.el.querySelector(q).focus()}else i.focus()}
 }
 repaint(){ // new language or theme: same moment, drawn again
  const s=this.st;this.crewKey='';this.appKey='';this.build();this.people();this.rewrite();this.pipsUp()}
 soft(){this.buildAgents();this.rewrite()}
 pipsUp(){const s=this.st.step;this.pips.innerHTML=[0,1,2].map(i=>`<button data-a="pip" data-v="${i}" class="${PIP[s]===i?'on':''}" aria-label="${T().tabs[i+1]}"></button>`).join('');this.pips.style.pointerEvents=s in PIP?'':'none'}
 head(t,b){return`<h2>${t}</h2>${b?`<div class="say">${b}</div>`:''}`}
 btns(...b){return`<div class="acts">${b.map(([a,l,c])=>`<button class="btn ${c}" data-a="${a}">${l}</button>`).join('')}</div>`}
 col_agents(){const t=T(),s=this.st,none=!s.agents.length,top=['claude','codex','antigravity'];
  const end=(id,st)=>{
   if(st==='ready'||st==='installed')return `<span class="end">${ic('check')}${t[st]}</span>`;
   if(st==='signin'||st==='unavailable')return `<span class="end"><button class="btn small" data-a="agent" data-v="${id}">${t[st]}</button></span>`;
   return `<span class="end"><i class="spin"></i>${st==='signing'?t.signing:t.installing}</span>`;
  };
  const row=(id,st)=>`<div class="row"><img class="logo ${st==='ready'?'':'off'}" src="${logo(id)}" alt=""><span class="nm">${NAMES[id]}</span>${end(id,st)}</div>`;
  const get=id=>`<div class="row"><img class="logo" src="${logo(id)}" alt=""><span class="nm">${NAMES[id]}</span><span class="end"><button class="btn small" data-a="get" data-v="${id}">${t.install}</button></span></div>`;
  return this.head(t.aT,none||s.first?t.a0B:t.aB)+`<div class="rows">${s.first?top.map(id=>{const a=s.agents.find(x=>x[0]===id);return a?row(...a):get(id)}).join('')+s.agents.filter(a=>!top.includes(a[0])).map(a=>row(...a)).join(''):s.agents.map(a=>row(...a)).join('')}</div>`
   +(s.more.length?`<div class="more"><span>${t.also}</span>${s.more.filter(id=>!s.first||!top.includes(id)).map(id=>`<button data-a="get" data-v="${id}" aria-label="${NAMES[id]}"><img src="${logo(id)}" alt=""><em>${NAMES[id]}</em></button>`).join('')}</div>`:'')
   +this.btns(['next',none?t.later:t.next,none?'line':'solid'])}
 col_computers(){const t=T();return this.head(t.cT,'')+`<div class="pts">${t.pts.map(([i,n,d],k)=>`<div data-p="${k}">${ic(i)}<b>${n}</b><span>${d}</span></div>`).join('')}</div>`+this.btns(['sign',t.si,'solid'],['signup',t.su,'line'],['later',t.later,'ghost'])+`<div class="fine">${t.paid}</div>`}
 col_wait(){const t=T();return this.head(t.wT,t.wB)+`<div class="acts"><button class="btn line" data-a="reopen">${t.reopen}${ic('external-link')}</button><button class="btn ghost" data-a="back">${t.back}</button></div>`}
 col_link(){const t=T(),o=this.st.other,mk=(k,c)=>`<span style="width:20px;height:20px;flex:none;display:block">${markSvg(k,c,dark())}</span>`;
  return this.head(o?t.dT.replace('ThinkPad',()=>esc(this.st.peer||'ThinkPad')):t.lT,o?t.dB:t.lB)+`<div class="rows"><div class="row">${mk('macbook','5f6670')}<span class="nm">${t.mac}</span><span class="end">${ic('check')}${t.linked}</span></div>`
  +(o?`<div class="row">${mk('thinkpad','5d7d9c')}<span class="nm">${esc(this.st.peer||'ThinkPad')}</span>${this.st.peer?'':ic('os-win').replace('class="ic"','class="ic" style="width:12px;height:12px"')}<span class="end">${ic('check')}${t.linked}</span></div>`
   :`<div class="row"><span class="off" style="width:20px;height:20px;flex:none">${markSvg('macbook','5f6670',dark())}</span><span class="two"><span class="nm">${t.other}</span><span class="ds">${t.otherD}</span></span><span class="end"><button class="btn small" data-a="copy">${this.copied?t.copied:t.copy}</button></span></div>`)
  +`<div class="row"><span class="ic" style="width:20px;height:20px;padding:1px">${ICON['globe-2']}</span><span class="two"><span class="nm">${t.phone}</span><span class="ds">${t.phoneD}</span></span></div></div>`+this.btns(['next',t.next,'solid'])}
 col_cloud(){const t=T();return this.head(t.tT,t.tB)+this.btns([this.st.signed?'new':'sign',this.st.signed?t.tN:t.tS,'solid'],['later',t.later,'ghost'])+`<div class="fine">${t.tF}</div>`}
 col_setup(){const t=T(),f=this.st.form,i=PICKS.indexOf(f.k),nb=d=>PICKS[(i+d+PICKS.length)%PICKS.length];
  return`<h2 class="plain">${t.nT}</h2><div class="pickr"><button data-a="shape" data-v="-1">${ic('chevron-left')}</button><span class="side">${markSvg(nb(-1),'5f6670',dark())}</span><span style="width:72px;height:72px;display:block">${markSvg(f.k,f.c,dark())}</span><span class="side">${markSvg(nb(1),'5f6670',dark())}</span><button data-a="shape" data-v="1">${ic('chevron-right')}</button></div>
  <input class="nameit" data-k="name" value="${esc(f.name)}" maxlength="24" aria-label="name"><div class="real">${MARK[f.k].real}</div>
  <div class="cols">${COLORS.map(c=>`<button data-a="color" data-v="${c}" class="${c===f.c?'on':''}" style="background:${tint(c,dark())}"></button>`).join('')}</div>
  <div class="who">${t.who}<span class="ppl">${f.ppl.length?'':`<span style="margin-right:12px">${t.only}</span>`}${avatar(t.me,0)}${f.ppl.map((m,i)=>avatar(m[0].toUpperCase(),i+1)).join('')}</span></div>
  <div class="mailbox"><input data-k="mail" maxlength="254" placeholder="${t.mail}" type="text" spellcheck="false"><button class="btn small" style="box-shadow:none;color:var(--mut)" data-a="add">${t.add}</button></div>`
  +this.btns(['create',t.create,'solid'],['back',t.back,'ghost'])+`<div class="fine">${t.nF}</div>`}

 /* ---------- every frame ---------- */
 tween(k,to,d=.6){const w=this.tweens[k]||(this.tweens[k]={v:to,a:to,b:to,t:-9});if(w.b!==to){w.a=w.v;w.b=to;w.t=this.T}return w.v=lerp(w.a,w.b,ramp(this.T,w.t,d))}
 frame(T_,dry){
  this.T=T_;for(let n=0;n<9;n++){const i=this.q.findIndex(e=>e.t<=T_);if(i<0)break;const e=this.q.splice(i,1)[0];e.f()}
  this.look();const T=this.T,s=this.st,step=s.step,c=this.cam,z=c.z,W=this.tw,wave=d=>W<-50?1:ramp(T-W,d*.235,.5,SWAY),lz=Math.min(1,Math.max(0,Math.log(z)/Math.log(12))),ending=step==='recap'||step==='home';
  this.comets=this.comets.filter(q=>q.end>T);const truth=step==='link'||ending||step==='wait'&&s.from==='link';this.real=this.tween('real',truth?1:0,.7);
  const other=this.tween('other',s.other||!truth?1:0,.5),conn=this.tween('conn',truth&&s.other?1:0,.6),cl=this.tween('cl',ending&&s.cloud?1:0,.6),near=(a,b)=>ramp(z,a,b-a,SWAY);
  const inTeam=step==='cloud'||step==='wait'&&s.from==='setup';this.sky=this.tween('sky',inTeam&&T>=this.c1?1:0,.6);this.skyT=T-this.c1;this.duo=this.tween('duo',step==='computers'&&this.at==='duo'?1:0,1.9);this.turn(this.duo);
  this.plugged=near(2.6,6)*(s.agents.length?1:0);this.rideOn=(1-this.real)*(1-this.tween('hush',step==='computers'||inTeam?1:0,.5))*(W<-50?1:ramp(T,W,.3));this.riding=RIDERS.map(R=>({...(riderAt(R,W<-50?T+31:T-W)||{}),id:R.id}));
  const gap=6/z**.85,way=[[M.hx+gap,0],[LAP.x,0],[LAP.x,LAP.y+LAP.hy+gap]];this.routes=[{pts:way,a:conn*.85},{pts:way,a:this.real*(1-conn)*(step==='link'||step==='wait'?.4:0),dash:1},{pts:[[-M.hx-gap,0],[CL.x,0],[CL.x,CL.y-CL.hy-gap]],a:cl*.85}];
  if(!dry){drawNet(this.back,this);drawRiders(this.back,this)}
  // the board
  this.w.setAttribute('transform',`translate(590 380) scale(${z}) translate(${-c.x} ${-c.y})`);if(this.zz!==z||this.nl!==this.lenses.length){this.zz=z;this.nl=this.lenses.length;for(const[g,k]of this.lenses){g.style.setProperty('--sw',1.25/(z*k));g.style.setProperty('--d1',3/(z*k));g.style.setProperty('--d2',5/(z*k))}}for(const[g,x,y]of this.pins){const s=`translate(${x} ${y}) scale(${1/z})`;if(g.s_!==s){g.s_=s;g.setAttribute('transform',s)}}
  this.hw.style.transform=`translate(${590-c.x*z}px,${380-c.y*z}px) scale(${z})`;
  for(const k in HERO){const h=k==='phone'?{x:PH.x,y:this.ph.Y,hx:PH.hy}:HERO[k],o=this.hero[k],m=h.hx+60/z,seen=Math.abs(h.x-c.x)*z<590+m*z&&Math.abs(h.y-c.y)*z<380+m*z;if(o.seen!==seen){o.seen=seen;o.g.style.visibility=seen?'':'hidden'}}
  // computers draw themselves the first time the net reaches them
  const H=this.hero,ink=(o,k)=>{if(o.k===k)return;o.k=k;o.p.forEach(p=>{if(k>=1){p.removeAttribute('pathLength');p.style.strokeDasharray=p.style.strokeDashoffset=''}else{p.setAttribute('pathLength',1);p.style.strokeDasharray='1 1';p.style.strokeDashoffset=1-k}});op(o.solid,k>0?1:0);op(o.back,k>0?1:0)};
  ink(H.mac,W<-50?1:ramp(T,.1,1.5,DRAW));const again=this.ink&&step==='link'?ramp(T,this.ink,1,DRAW):1;ink(H.laptop,Math.min(wave(3),again));ink(H.phone,wave(2));ink(H.cloud,wave(3));
  const lapOn=truth?other:1,lapGhost=truth&&!s.other&&step!=='recap'&&step!=='home'?this.real:0;op(H.laptop.solid,H.laptop.k>0?lapOn:0);op(H.laptop.back,H.laptop.k>0?Math.max(lapOn,lapGhost):0);op(H.laptop.scr,lapOn*wave(3.6)*(again<1?ramp(T,this.ink+.6,.5):1));op(H.laptop.ghost,lapGhost);
  const phg=step==='link'||step==='wait'&&s.from==='link'?this.real:0;op(H.phone.solid,1-this.real);op(H.phone.scr,(1-this.real)*wave(2.6));op(H.phone.back,Math.max(1-this.real,phg));op(H.phone.ghost,phg);
  const own=this.tween('own',step==='setup'||ending&&s.cloud?1:0,.5),cloudOn=(ending||truth?1-this.real:1)*(1-own);op(H.cloud.g,cloudOn);op(H.cloud.ghost,0);op(H.cloud.scr,wave(3.6));op(this.pick,own);op(H.mac.ghost,0);op(H.mac.p[1],ending&&this.tweens.app&&this.tweens.app.v>.5?0:1);
  op(H.mac.scr,W<-50?1:ramp(T,.75,.5));
  // names
  const label=(k,o,str)=>{const n=this.names[k];op(n.g,o);if(str&&n.s!==str){n.s=str;n.n.textContent=str}};const t=TEXT[LANG];label('mac',W<-50?1:ramp(T,3.2,.5));label('laptop',Math.max(lapOn,lapGhost)*wave(4.4),truth&&!s.other?t.other:(truth&&s.peer||'ThinkPad'));label('phone',Math.max(1-this.real,phg)*wave(3.4));label('cloud',Math.max(cloudOn,own)*wave(4.4)*Math.max(0,1-this.sky*2.5),step==='setup'?s.form.name:s.cloud&&ending?s.cloud.name:t.cloudpc);
  // words on the board
  const sign=this.tween('sign',step==='open'||ending?1:0,.5);op(this.brandEl,sign*(W<-50?1:ramp(T,2.9,.7)));op(this.lineEl,sign*(W<-50?1:ramp(T,3.7,.8)));const go=step==='open'?(W<-50?1:ramp(T,4.7,.4)):Math.max(0,1-ramp(T,this.t0,.25));op(this.goEl,go);this.goEl.style.visibility=go<.05||ending?'hidden':'';this.hw.style.pointerEvents='none';
  const C=this.col;if(C){const f=this.fl;if(!C.pinned){this.place(C.el,C.d);const e=f?f.ease(this.k):1;op(C.el,step==='computers'&&this.cam.z>5&&!f?0:f?ramp(e,.76,.22):1);if(!f&&this.at&&!(step==='computers'&&!this.docked&&this.s0>1e8&&this.at==='agents')){C.pinned=true;C.el.style.transform='';op(C.el,1);C.el.classList.add('on')}}}
  if(this.old){this.place(this.old.el,this.old.d);const o=1-ramp(T,this.old.t0,.3);op(this.old.el,o);if(o<=0){this.old.el.remove();this.old=null}}
  op(this.veil,this.tween('veil',C&&(C.pinned||this.fl&&this.k>.72)?1:0,.45));this.veil.style.width=this.tween('veilW',{pair:600,got:600,team:396}[this.at]||436,1.2)+'px';
  op(this.pips,step in PIP?this.tween('pip',C&&C.pinned&&!this.fl?1:0,.3):0);
  this.tickAgents(T,z,lz);this.tickLaptop(T,z,near,lapOn);this.tickTeam(T,z,near);this.tickApp(T,z,ending);
 }
 tickAgents(T,z,lz){const A=this.ag,n=A.live.length,u=T-(this.a0||0),on=n?(this.tw>-50&&this.st.step==='open'?0:Math.max(0,Math.floor((u-1.2)/3.2))%n):-1,v=u<1.2?9:(u-1.2)%3.2;
  A.rows.forEach(r=>{op(r.hot,A.live[on]===r?1:0);r.spin&&r.spin.setAttribute('transform',`rotate(${T*300%360} ${r.ex} ${r.ey})`)});
  A.views.forEach((q,i)=>{op(q.q,i===on?ramp(v,0,.25):0);if(i!==on)return;q.L.forEach(([p,y,l],j)=>p.setAttribute('d',`M${A.lx} ${y}h${Math.max(.01,l*ramp(v,.25+j*.3,.55,DRAW))}`));q.a&&op(q.a,ramp(v,.4,.3));q.b&&op(q.b,ramp(v,1,.3));q.spin&&q.spin.setAttribute('transform',`rotate(${T*300%360} ${q.at[0]} ${q.at[1]})`)});
  const vis=this.plugged*(this.st.step==='recap'||this.st.step==='home'?0:1),k=Math.max(.35,Math.min(1.12,z/12)),gap=Math.min(88,350/Math.max(1,A.n-1))*k,near=Math.min(48,190/Math.max(1,A.n-1))*k;op(A.top,vis);if(vis<=0)return;
  A.plugs.forEach(p=>{const b=this.born[p.id]||0,a=ramp(T,b,.45),x=p.o*gap,y=-(70-Math.abs(p.o)**1.6*3.6)*k-(1-a)*16-2.4*(1-Math.cos(T*2.1+p.i*1.3)),to=p.o*near,s=.95*k,hot=A.live[on]&&A.live[on].id===p.id;p.im.setAttribute('transform',`translate(${x} ${y}) scale(${s})`);op(p.im,a*(p.live?1:.42));const y0=y+27*k;p.wire.setAttribute('d',cubic(`${x} ${y0}`,`${x} ${y0+20*k}`,`${to} ${-24*k}`,`${to} -5`));op(p.wire,ramp(T,b+.25,.35));p.wire.style.stroke=hot?'var(--i242)':'';
   if(p.dot){const u=(T/(hot?.9:2.1)+p.i*.31)%1,v=1-u,B=(a,b,c,d)=>v*v*v*a+3*v*v*u*b+3*v*u*u*c+u*u*u*d;p.dot.setAttribute('cx',B(x,x,to,to));p.dot.setAttribute('cy',B(y0,y0+20*k,-24*k,-5));op(p.dot,ramp(T,b+.7,.3))}})}
 tickLaptop(T,z,near,lapOn){const st=this.st.step,ui=near(2,3);op(this.lapUI,ui);op(this.lapLogo,(1-near(1.2,2.1))*(this.tw<-50?1:ramp(T,this.tw+1.2,.3)));
  const busy=st==='computers'&&this.s0<1e8,raw=busy?T-this.s0:-1,u=raw>=16.6?(raw-16.6)%16.6:raw,late=busy?1-ramp(u,15.9,.5):1,show=busy?u:st==='computers'?-1:15;
  this.deskL.set(show,late);op(this.mir,near(1.5,2.4)*(1-this.real));this.deskP.set(show,late);
  const p=this.deskL.at(u),seg=!busy||u<.3?-1:u<4.3?0:u<11.2?1:2,hv=busy?ramp(u,.3,.3)*late*(1-ramp(u,8.4,.3)+ramp(u,11.3,.3)):0,mv=busy?ramp(u,8.7,.35)*(1-ramp(u,10.9,.3)):0,up=this.ph,far=EASE(this.duo);
  this.hands.forEach((h,i)=>{h.at(...this.lapXY(...p.cc));h.flip(p.cc[0]>200);op(h,seg===i?hv:0)});this.you.at(...this.lapXY(...p.me));op(this.you,mv);
  this.curC.setAttribute('transform',`translate(${p.cc}) scale(1.5)`);op(this.curC,hv*far);this.curM.setAttribute('transform',`translate(${p.me}) scale(1.5)`);op(this.curM,mv);
  this.finger.at(up.X+(p.me[0]-149)*up.u,up.Y+(p.me[1]-90)*up.u);op(this.finger,mv);ringAt(this.fingR,0,0,(u-9.05)/.6);
  // what one shows, the other shows: light both ways on the short line between them
  const a=LAP.y+LAP.hy+5/z,b=up.top-5/z,sy=far>.98&&b>a?ramp(T,this.s1+1.5,.5):0;op(this.sync,st==='computers'?sy:0);if(sy>0){this.syncW.setAttribute('d',`M${LAP.x} ${a}V${b}`);this.syncD.forEach((c,i)=>{const k=(T*.8+i*.5)%1,q=i<2?k:1-k;c.setAttribute('cx',LAP.x);c.setAttribute('cy',lerp(a,b,q));c.setAttribute('r',2.6/z);op(c,Math.sin(Math.PI*k))})}
  // the sentence: out of the Mac, along the line, onto the ThinkPad
  const B=this.bubble;let o=0;if(st==='computers'){const dock=[LAP.x,LAP.y+(622-322)/8.39],go=this.ride&&this.ride[0]>=this.t0;
   if(this.docked){B.at(...dock);o=1-ramp(T,this.s1,.4)}else if(go){const e=this.fl?Math.min(1,this.fl.ease(Math.min(1,this.k*1.08))):1,w=this.bw||(this.bw=new Way([[0,0],[LAP.x,0],dock],14));B.at(...w.at(e*w.len));o=1}else{B.at(0,-8*(1-ramp(T,this.t0+.35,.25,SWAY)));o=ramp(T,this.bub,.2)}
   const pop=go?1:.86+.14*ramp(T,this.bub,.35,bez(.3,1.6,.5,1));B.inner.setAttribute('transform',`scale(${pop}) translate(${-B.bw/2} -18)`)}
  op(B,o);if(this.col&&st==='computers')this.col.el.querySelectorAll('[data-p]').forEach(e=>e.classList.toggle('on',+e.dataset.p===seg))}
 tickTeam(T,z,near){const st=this.st.step,on=this.sky,first=T-this.c1,u=T-this.c0,back=ramp(u,14,1.3,SWAY);op(this.mates,on);op(this.cloudLogo,(1-near(1.2,1.9))*(this.tw<-50?1:ramp(T,this.tw+1.3,.3)));op(this.teamUI,near(1.3,2)*on);
  this.cells.forEach((c,i)=>{const w=SAID[i],gone=1-ramp(u,14.6,.5);c.m.forEach((g,j)=>op(g,ramp(u,w[j],.35)*gone));c.roll.setAttribute('transform',`translate(0 ${-47*ramp(u,(w[2]??1e9)-.15,.45,SWAY)*(u<15.2?1:0)})`);const work=w.some((a,j)=>!(j&1)&&u>=a&&u<w[j+1]);op(c.spin,work?1:0);op(c.tick,u>w[1]&&!work?gone:0);c.spin.setAttribute('transform',`rotate(${T*300%360} ${c.cx} 11.5)`)});
  this.tags.forEach(g=>op(g,Math.max(0,on*1.7-.7)));op(this.tab,on*ramp(first,.9,.4));
  this.staff.forEach((f,i)=>{const h=HOPS.find(h=>h.who===i),k=h?ramp(u,h.t,h.d,SWAY)*(1-back):0,p=h?h.W.at(k*h.W.len):HOME[i],r=17/z,out=Math.min(...AREA.map(a=>Math.max(Math.abs(p[0]-a.x)-a.hx,Math.abs(p[1]-a.y)-a.hy))),v=on*ramp(first,.35+i*.22,.4)*Math.max(0,Math.min(1,(out+r*.2)/(r*.9)));
   f.g.at(...p);op(f.g,v);const side=h&&i!==1&&k>.5?1:0;op(f.under,side?0:1);op(f.side,side);
   // plugged in: a bright line from the person to the computer they are at
   const near=AREA.map(a=>[a,Math.hypot(p[0]-a.x,p[1]-a.y)]).sort((a,b)=>a[1]-b[1])[0][0],flat=Math.abs(p[1]-near.y)<2,s=flat?Math.sign(near.x-p[0]):Math.sign(near.y-p[1]),still=!h||k<.002||k>.998,len=(flat?Math.abs(near.x-p[0])-near.hx:Math.abs(near.y-p[1])-near.hy)-r*1.1-3/z;
   f.w.setAttribute('d',flat?`M${p[0]+s*r*1.1} ${p[1]}h${s*Math.max(.01,len)}`:`M${p[0]} ${p[1]+s*r*1.1}v${s*Math.max(.01,len)}`);op(f.w,v*this.tween('w'+i,still&&len>.5?1:0,.3))});
  this.folk.forEach(f=>{const v=this.tween('crew'+f.i,st==='setup'?1:0,.4)*near(3,4.4);op(f.g,v);op(f.l,v)})}
 tickApp(T,z,ending){const o=this.tween('app',ending&&(this.st.step==='home'||this.at==='dive'||z<1.4&&this.at==='wide')?1:0,.35);op(this.app,o);this.app.style.visibility=o<.01?'hidden':'';if(o>0){const k=this.appK();if(this.appKey!==k){this.appKey=k;this.app.innerHTML=this.home()}const kz=Math.min(1,Math.max(0,Math.log(z/2)/Math.log(13)));{const u=lerp(3.4,.65,kz**3);if(this.ru!==u){this.ru=u;const d=rr(...DEV.mac.s.slice(0,4),u);this.hero.mac.p[1].setAttribute('d',d);this.hero.mac.clip.setAttribute('d',d)}this.app.style.borderRadius=u*1180/64+'px';const sc=z*M.scr.w/1180;this.app.style.boxShadow=`0 0 0 ${1.25/sc}px var(--i207)`}const r=this.dv&&(this.at==='dive'||this.st.step==='home')?T-this.dv[0]-this.dv[1]*.62:-1;
    this.app.querySelectorAll('.rise').forEach((n,i)=>{const q=ramp(r,.12*i,.5);op(n,q);n.style.transform=`translateY(${(1-q)*10}px)`});this.app.querySelectorAll('.tile').forEach((n,i)=>{const q=ramp(r,.1+i*.13,.4,bez(.3,1.5,.5,1));n.style.transform=`scale(${.4+.6*q})`;op(n,Math.min(1,q*1.4))})}
  this.app.style.pointerEvents=this.st.step==='home'?'auto':'none'}
 appK(){const s=this.st;return JSON.stringify([s.agents,s.signed,s.other,s.cloud,LANG,THEME])}
 home(){
  const t=T(),s=this.st,c=s.cloud,tile=(h,x='')=>`<span class="tile ${x}">${h}</span>`,ag=(s.agents.find(a=>a[1]==='ready')||['builtin'])[0];
  return `<div class="sb"><div class="tiles">${tile(markSvg('macbook','5f6670',dark()),'on')}${s.other?tile(markSvg('thinkpad','5d7d9c',dark())):''}${c?tile(markSvg(c.k,c.c,dark())):''}${tile(ic('plus'))}</div><div class="hr"></div>
  <div class="t">${ic('os-apple')}${t.mac}<span class="ic dots">${ICON.ellipsis}</span><span class="r">${ic('square-pen')}</span></div><div class="c">${ic('chevron-down').replace('class="ic"','class="ic" style="width:14px;height:14px"')}${t.chats}<span class="r">${ic('plus')}${ic('search')}</span></div>
  <div class="b">${s.signed&&!PREVIEW?avatar(t.me,0):s.signed?avatar('A',0)+`<span style="color:var(--tx)">${t.acct}</span>`+ic('chevron-down').replace('class="ic"','class="ic" style="width:12px;height:12px"'):ic('log-in')+t.signinS}<span class="r">${ic('settings')}</span></div></div>
  <div class="mn"><div class="corner">${markSvg('macbook','5f6670',dark())}</div><h1 class="rise">${t.today}</h1><div class="rise tray">${markSvg('macbook','5f6670',dark())}${t.mac}${ic('chevron-down')}</div>
  <div class="comp rise"><span class="ph">${t.ask}</span><span class="ic pl">${ICON.plus}</span><span class="ag"><img src="${logo(ag)}" alt="">${NAMES[ag]||'PuppyOne'}${ic('chevron-down')}</span><span class="sd">${ic('arrow-up')}</span></div><div class="term">${ic('terminal')}${t.term}</div></div>`;
 }
 kill(){this.dead=true;this.root.innerHTML='';this.root.onclick=this.root.oninput=this.root.onkeydown=null}
}

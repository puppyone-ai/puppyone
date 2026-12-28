/* The board is a lattice. Every computer stands on a point; every cable runs straight along it. */
const P=132,HERO={mac:{n:[0,0],s:.7},laptop:{n:[2,-1],s:.62},phone:{n:[2,0],s:.72},cloud:{n:[-2,1],s:.8}};
DEV.mac={w:84,h:112,b:[0,4],s:[-32,-102,64,41.22,3.4],p:[rr(-42,-112,84,98,7),rr(-32,-102,64,41.22,3.4),'M4 -36H32',el(-28,-36,1.6,1.6),poly([[-35,-14],[-38,0],[38,0],[35,-14]])]};
for(const k in HERO){const h=HERO[k],d=DEV[k];h.x=h.n[0]*P;h.y=h.n[1]*P;h.hx=d.w*h.s/2;h.hy=d.h*h.s/2;h.floor=h.y+h.hy;if(d.s)h.scr={x:h.x+d.s[0]*h.s,y:h.floor+d.s[1]*h.s,w:d.s[2]*h.s,h:d.s[3]*h.s}}
const key=(c,r)=>c+','+r,heroAt={};for(const k in HERO)heroAt[key(...HERO[k].n)]=HERO[k];
const KIND=['macbook','imacg3','lisa','imacg4','nextcube','thinkpad','mac1984','spectrum','alto','macpro13','apple2','cray1'],MS=2.85;
/* where a face sits on each old computer, in its own 24 units */
const EYE={macbook:[12,9.7],imacg3:[12,8.8],lisa:[8.5,9.9],imacg4:[12,7.4],nextcube:[7.6,14.4],thinkpad:[12,9.7],mac1984:[12,8.1],spectrum:[8.6,12.4],alto:[12,9],macpro13:[12,12.4],apple2:[12,7.1],cray1:[12,9.4]};
const SHAPE={};{const v=S('svg',{width:0,height:0,style:'position:absolute'},document.body);for(const k in MARK){const g=S('g',{},v);MARK[k].l.forEach(([d])=>S('path',{d},g));const b=g.getBBox();SHAPE[k]={cx:b.x+b.width/2,cy:b.y+b.height/2,hx:b.width/2*MS,hy:b.height/2*MS,p:MARK[k].l.map(([d])=>new Path2D(d))}}v.remove()}
const CLEAR=(c,r)=>Math.abs(c)<=3&&(r===2||r===3)||c<=-5&&r===-2,COLS=9,ROWS=6,NODES=[],node_={};
for(let r=-ROWS;r<=ROWS;r++)for(let c=-COLS;c<=COLS;c++){const h=heroAt[key(c,r)],k={'-3,0':'imacg4','-2,0':'mac1984','-3,1':'apple2'}[key(c,r)]||KIND[(((c*5+r*3+3)%12)+12)%12],n={c,r,x:c*P,y:r*P,h,k,gone:CLEAR(c,r),d:Math.abs(c)+Math.abs(r),hx:h?h.hx:SHAPE[k].hx,hy:h?h.hy:SHAPE[k].hy};NODES.push(n);node_[key(c,r)]=n}
/* agents ride the lattice: straight lines, one stop at a time, always the same trips */
const RIDERS=(()=>{let s=7;const rnd=()=>(s=(s*16807)%2147483647)/2147483647,ids=['claude','codex','antigravity','claude','cursor','codex','gemini','claude','codex','antigravity','copilot','claude','codex','claude','opencode','antigravity','claude','codex','cursor','claude'];
 return ids.map((id,i)=>{const hops=[];let c=0,r=0,t=i*.12,pc=0,pr=0;const first=[[1,0],[-1,0],[0,-1],[0,1]][i%4];
  for(let n=0;n<60;n++){let o=[[1,0],[-1,0],[0,1],[0,-1]].filter(([a,b])=>Math.abs(c+a)<=5&&r+b>=-2&&r+b<=5&&!CLEAR(c+a,r+b)&&!(c+a===pc&&r+b===pr));if(!n)o=[first];if(!o.length)o=[[pc-c,pr-r]];const[a,b]=n<3&&n?(o.find(q=>q[0]===first[0]&&q[1]===first[1])||o[rnd()*o.length|0]):o[rnd()*o.length|0];
   pc=c;pr=r;c+=a;r+=b;const stay=heroAt[key(c,r)]?0:n<2?.12:.7+rnd()*2.2;hops.push({t,a:[pc,pr],b:[c,r],stay});t+=.62+stay}
  return{id,hops,end:t}})})();
const riderAt=(R,t)=>{t=t<0?-1:t%R.end;if(t<0)return null;let h=R.hops[0];for(const q of R.hops){if(q.t>t)break;h=q}const k=SWAY((t-h.t)/.62),sit=t-h.t-.62;return{x:lerp(h.a[0],h.b[0],k)*P,y:lerp(h.a[1],h.b[1],k)*P,n:node_[key(...h.b)],sit:sit>0&&h.stay>.3?Math.min(1,sit/.22)*Math.min(1,Math.max(0,(h.stay-sit)/.22)):0}};
/* a route along the lattice, corners rounded for the camera */
class Way{constructor(pts,r=0){const o=[];const add=(x,y)=>{const l=o[o.length-1];if(!l||Math.hypot(l[0]-x,l[1]-y)>1e-6)o.push([x,y,l?l[2]+Math.hypot(l[0]-x,l[1]-y):0])};
  pts=pts.filter((p,i)=>!i||Math.hypot(p[0]-pts[i-1][0],p[1]-pts[i-1][1])>1e-6);
  pts.forEach((p,i)=>{const a=pts[i-1],b=pts[i+1];if(!r||!a||!b)return add(...p);const la=Math.hypot(p[0]-a[0],p[1]-a[1]),lb=Math.hypot(b[0]-p[0],b[1]-p[1]),q=Math.min(r,la/2,lb/2),A=[p[0]+(a[0]-p[0])*q/la,p[1]+(a[1]-p[1])*q/la],B=[p[0]+(b[0]-p[0])*q/lb,p[1]+(b[1]-p[1])*q/lb];for(let j=0;j<=14;j++){const t=j/14,s=1-t;add(s*s*A[0]+2*s*t*p[0]+t*t*B[0],s*s*A[1]+2*s*t*p[1]+t*t*B[1])}});
  this.o=o;this.len=o[o.length-1][2]}
 at(u){const o=this.o;u=Math.max(0,Math.min(this.len,u));let i=1;while(i<o.length-1&&o[i][2]<u)i++;if(o.length<2)return[o[0][0],o[0][1]];const a=o[i-1],b=o[i],k=(u-a[2])/((b[2]-a[2])||1);return[lerp(a[0],b[0],k),lerp(a[1],b[1],k)]}}
const between=(a,b)=>Math.abs(a[1]-b[1])>P*1.4&&Math.abs(a[0]-b[0])>P?[a,[a[0],0],[b[0],0],b]:[a,[b[0],a[1]],b];
/* the smoothest way to pan and zoom at once (van Wijk & Nuij): pull back, travel, push in */
const smoothZoom=(w0,w1,d,q=1.42)=>{if(d<1){const S=Math.log(w1/w0)/q;return{S:Math.abs(S),at:t=>[d*t,w0*Math.exp(q*t*S)]}}
 const q2=q*q,b0=(w1*w1-w0*w0+q2*q2*d*d)/(2*w0*q2*d),b1=(w1*w1-w0*w0-q2*q2*d*d)/(2*w1*q2*d),r0=Math.log(Math.sqrt(b0*b0+1)-b0),r1=Math.log(Math.sqrt(b1*b1+1)-b1),S=(r1-r0)/q,c0=Math.cosh(r0);
 return{S,at:t=>{const s=t*S;return[Math.max(0,Math.min(d,w0/(q2)*(c0*Math.tanh(q*s+r0)-Math.sinh(r0)))),w0*c0/Math.cosh(q*s+r0)]}}};
const INK={};const inks=()=>{const k=THEME;if(INK[k])return INK[k];const c=getComputedStyle(document.body),o={};['--canvas','--i35','--i58','--i74','--i138','--i154','--i207','--i242'].forEach(n=>o[n]=c.getPropertyValue(n).trim());return INK[k]=o};
const PICS={};const loadPics=()=>Promise.all(Object.keys(LOGO).flatMap(id=>LOGO[id].map((u,i)=>new Promise(ok=>{const m=new Image;m.onload=()=>{const c=document.createElement('canvas');c.width=c.height=96;const w=m.naturalWidth||96,h=m.naturalHeight||96,k=96/Math.max(w,h);c.getContext('2d').drawImage(m,(96-w*k)/2,(96-h*k)/2,w*k,h*k);PICS[id+i]=c;ok()};m.onerror=ok;m.src=u}))));

/* the team's cloud: a few round puffs around four points of the net, sizes in board units from its middle */
const SKY={x:-330,y:66,puffs:[[-86,62,58],[78,62,58],[-78,-56,66],[72,-58,62],[0,-78,66],[-80,4,52],[74,4,50]],base:120};
const skyEdge=(y,side)=>SKY.x+side*Math.max(...SKY.puffs.map(([a,b,r])=>{const d=r*r-(y-SKY.y-b)**2;return d>0?side*a+Math.sqrt(d):-1e9}));
const TEAM_=new Set(['-3,0','-2,0','-3,1']);
/* everything behind the big computers */
function drawNet(x,f){
 const{x:cx,y:cy,z}=f.cam,I=inks(),real=f.real,R=f.res,T=f.T,W=1180,H=760;x.setTransform(R,0,0,R,0,0);x.clearRect(0,0,W,H);
 const X=v=>(v-cx)*z+590,Y=v=>(v-cy)*z+380;
 // dots: the same lattice, finer and finer
 const oct=Math.floor(Math.log2(z)+1e-6),fr=z/2**oct,g=22*fr;x.fillStyle=I['--i58'];
 const dots=(step,off,al)=>{if(al<.02)return;x.globalAlpha=al;const x0=X(0),y0=Y(0);let ix=Math.ceil((-2-x0)/step),iy0=Math.ceil((-2-y0)/step);x.beginPath();for(;x0+ix*step<W+2;ix++)for(let iy=iy0;y0+iy*step<H+2;iy++){if(off&&!(ix&1)&&!(iy&1))continue;const px=x0+ix*step,py=y0+iy*step;x.rect(px-.9,py-.9,1.8,1.8)}x.fill()};
 dots(g,0,.62);dots(g/2,1,.62*Math.max(0,fr-1)**1.4);
 // the cloud puffs up under the four computers
 const sky=f.sky||0;if(sky>.01){const pop=bez(.3,1.35,.5,1),p=new Path2D,g2=f.skyT??9;const grow=SKY.puffs.map((q,i)=>pop(Math.min(1,Math.max(0,(g2-i*.09)/.75))));SKY.puffs.forEach(([a,b,r],i)=>{const k=grow[i]*z*r;if(k<=0)return;const px=X(SKY.x+a),py=Y(SKY.y+b);p.moveTo(px+k,py);p.arc(px,py,k,0,7)});
  const lo=Math.min(grow[0],grow[1]),hi=Math.min(1,grow[4]);if(lo>0){const top=lerp(62-58*lo,-70,hi),low=62+58*lo;p.rect(X(SKY.x-86),Y(SKY.y+top),164*z,(low-top)*z)}x.strokeStyle=I['--i207'];x.lineWidth=2.5;x.globalAlpha=sky;x.stroke(p);x.globalAlpha=1;x.fillStyle=I['--canvas'];x.fill(p);x.globalAlpha=sky;x.fillStyle=dark()?'rgba(255,255,255,.028)':'rgba(45,43,38,.03)';x.fill(p);
  x.save();x.clip(p);x.fillStyle=I['--i138'];dots(g/2,0,.5*sky);x.restore();x.globalAlpha=1}
 const wave=d=>f.tw<-50?1:ramp(T-f.tw,d*.235,.42,SWAY),gap=6/z**.85,vis=(a,b,c,d)=>Math.max(a,c)>-20&&Math.min(a,c)<W+20&&Math.max(b,d)>-20&&Math.min(b,d)<H+20;
 // cables
 x.lineCap='round';x.lineJoin='round';x.strokeStyle=I['--i207'];x.lineWidth=1.15;const seg=(a,b,al,dash)=>{const X0=X(a[0]),Y0=Y(a[1]),X1=X(b[0]),Y1=Y(b[1]);if(al<.01||!vis(X0,Y0,X1,Y1))return;x.globalAlpha=al;x.setLineDash(dash||[]);x.beginPath();x.moveTo(X0,Y0);x.lineTo(X1,Y1);x.stroke()};
 const base=.42*(1-real)+.09*real,mine=f.routes,open=ramp(z,1,.8),seen=n=>n.gone?open:1;
 for(const n of NODES)for(const[a,b]of[[1,0],[0,1]]){const m=node_[key(n.c+a,n.r+b)];if(!m)continue;const lo=n.d<=m.d?n:m,hi=lo===n?m:n,k=wave(lo.d+.25);if(k<=0)continue;const e=(q,o)=>{const live=!real||q.h&&f.on(q.h)>.5,s=(live?1:0)*(q.h===HERO.phone?1-f.duo:1);const dx=Math.sign(o.x-q.x),dy=Math.sign(o.y-q.y);return[q.x+dx*(q.hx+gap)*s,q.y+dy*(q.hy+gap)*s]},A=e(lo,hi),B=e(hi,lo);
  let al=base*Math.min(seen(n),seen(m));if(n.h===HERO.mac||m.h===HERO.mac)if(b&&f.plugged>0&&(lo.r+hi.r)<0)al*=1-f.plugged;seg(A,[lerp(A[0],B[0],k),lerp(A[1],B[1],k)],al)}
 for(const r of mine)if(r.a>.01)for(let i=1;i<r.pts.length;i++)seg(r.pts[i-1],r.pts[i],r.a,r.dash?[3,5]:null);
 x.setLineDash([]);
 // light running along a cable
 for(const c of f.comets){const k=c.u(T);if(k===null)continue;const head=k*c.way.len,tail=Math.min(120,170/z+14);for(let i=10;i>0;i--){const a=c.way.at(head-tail*i/10),b=c.way.at(head-tail*(i-1)/10);x.globalAlpha=(1-i/10.5)**1.6*c.fade(T);x.strokeStyle=I['--i242'];x.lineWidth=2.4;x.beginPath();x.moveTo(X(a[0]),Y(a[1]));x.lineTo(X(b[0]),Y(b[1]));x.stroke()}
  const q=c.way.at(head),px=X(q[0]),py=Y(q[1]),gl=x.createRadialGradient(px,py,0,px,py,46);gl.addColorStop(0,dark()?'rgba(255,255,255,.34)':'rgba(45,43,38,.2)');gl.addColorStop(1,'rgba(128,128,128,0)');x.globalAlpha=c.fade(T);x.fillStyle=gl;x.beginPath();x.arc(px,py,46,0,7);x.fill();x.fillStyle=I['--i242'];x.beginPath();x.arc(px,py,3.2,0,7);x.fill()}
 // all the other computers
 const lit={};if(real<1)for(const q of f.riding)if(q.sit>0&&q.n)lit[key(q.n.c,q.n.r)]=q.sit*f.rideOn;
 for(const n of NODES){const here=seen(n)*(TEAM_.has(key(n.c,n.r))?1-sky:n.h?1:1-.9*sky),X0=X(n.x),Y0=Y(n.y);if(here<.01||X0<-60*z||X0>W+60*z||Y0<-60*z||Y0>H+60*z)continue;
  if(real>0&&!(n.h&&f.on(n.h)>.5)){x.globalAlpha=real*.75*here;x.fillStyle=I['--i138'];x.beginPath();x.arc(X0,Y0,2.6,0,7);x.fill()}
  if(n.h===HERO.phone&&f.duo>0){x.globalAlpha=f.duo;x.fillStyle=I['--i207'];x.beginPath();x.arc(X0,Y0,2.6,0,7);x.fill()}
  if(n.h||real>=1)continue;const k=wave(n.d);if(k<=0)continue;const s=SHAPE[n.k],m=MS*z;x.setTransform(R*m,0,0,R*m,R*(X0-s.cx*m),R*(Y0-s.cy*m));x.globalAlpha=(1-real)*here*Math.min(1,k*2);x.fillStyle=I['--canvas'];s.p.forEach(p=>x.fill(p));x.lineWidth=1.15/m;x.strokeStyle=I['--i207'];x.globalAlpha=(1-real)*here*(.36+.62*(lit[key(n.c,n.r)]||0));if(k<1)x.setLineDash([70*k,90]);s.p.forEach(p=>x.stroke(p));x.setLineDash([]);x.setTransform(R,0,0,R,0,0)}
 x.globalAlpha=1}
/* agents in front of everything */
function drawRiders(x,f){const{x:cx,y:cy,z}=f.cam,R=f.res,I=inks();x.setTransform(R,0,0,R,0,0);const a=f.rideOn*(1-ramp(z,2.6,2.2));if(a<=.01)return;
 for(const q of f.riding){if(!q.x&&!q.y)continue;let wx=q.x,wy=q.y;if(q.sit&&q.n&&!q.n.h){const s=SHAPE[q.n.k],e=EYE[q.n.k];wx+=(e[0]-s.cx)*MS*q.sit;wy+=(e[1]-s.cy)*MS*q.sit}
  const h=NODES.find(n=>n.h&&Math.abs(n.x-q.x)<n.hx+8&&Math.abs(n.y-q.y)<n.hy+8);const o=a*(h?0:1),px=(wx-cx)*z+590,py=(wy-cy)*z+380,s=17*z**.62;if(o<.02||px<-20||px>1200||py<-20||py>780)continue;
  x.globalAlpha=o;x.fillStyle=I['--canvas'];x.beginPath();x.arc(px,py,s*.72,0,7);x.fill();const im=PICS[q.id+(dark()?0:1)];im&&x.drawImage(im,px-s/2,py-s/2,s,s)}
 x.globalAlpha=1}

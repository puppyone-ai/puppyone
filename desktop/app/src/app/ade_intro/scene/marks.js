// Computer silhouettes: same geometry as desktop/ui/src/ui/components/computer_mark.rs (24 × 24)
const rr=(x,y,w,h,r)=>{r=Math.min(r,w/2,h/2);return `M${x+r} ${y}H${x+w-r}A${r} ${r} 0 0 1 ${x+w} ${y+r}V${y+h-r}A${r} ${r} 0 0 1 ${x+w-r} ${y+h}H${x+r}A${r} ${r} 0 0 1 ${x} ${y+h-r}V${y+r}A${r} ${r} 0 0 1 ${x+r} ${y}Z`};
const el=(x,y,a,b)=>`M${x-a} ${y}A${a} ${b} 0 1 1 ${x+a} ${y}A${a} ${b} 0 1 1 ${x-a} ${y}Z`;
const pg=p=>'M'+p.map(q=>q.join(' ')).join('L')+'Z';
const MARK={
 macbook:{n:'This Mac',real:'MacBook · 2006',l:[[rr(3,3.5,18,12.5,2)+rr(4.6,5,14.8,9.4,1)],[rr(1,17,22,2.6,1.3)]]},
 imacg3:{n:'Bondi',real:'iMac G3 · 1998',l:[[pg([[8.6,19.4],[15.4,19.4],[16.4,22],[7.6,22]]),.7],['M6 2H18A4 4 0 0 1 22 6V14.4C22 17.4 19.4 19.6 16 19.6H8C4.6 19.6 2 17.4 2 14.4V6A4 4 0 0 1 6 2Z'+rr(5,4,14,9.6,1.4)]]},
 nextcube:{n:'Cube',real:'NeXT Cube · 1988',l:[[pg([[12,2],[21,6.6],[12,11.2],[3,6.6]])],[pg([[3,6.6],[12,11.2],[12,22],[3,17.4]]),.76],[pg([[12,11.2],[21,6.6],[21,17.4],[12,22]]),.52]]},
 imacg4:{n:'Lamp',real:'iMac G4 · 2002',l:[['M5 22.2A7 4.4 0 0 1 19 22.2Z',.7],[rr(11.2,12.2,1.6,6.4,.8)],[rr(3.5,2,17,10.8,1.6)+rr(4.9,3.4,14.2,8,.8)]]},
 apple2:{n:'Green screen',real:'Apple II · 1977',l:[[rr(6,1.8,12,10.6,1.6)+rr(7.6,3.4,8.8,7.4,.9)],[rr(8.4,12.4,7.2,2.2,0),.7],['M2.6 14.6H21.4A1 1 0 0 1 22.36 15.87L20.86 21.07A1 1 0 0 1 19.9 21.8H4.1A1 1 0 0 1 3.14 21.07L1.64 15.87A1 1 0 0 1 2.6 14.6Z'+rr(5.2,16.8,13.6,1.1,.55)+rr(5.8,19,12.4,1.1,.55)]]},
 lisa:{n:'Lisa',real:'Lisa · 1983',l:[[rr(1.5,4,21,13,1.8)+rr(3.2,5.7,10.6,8.4,.8)+rr(15.6,6.6,5,1.3,.4)+rr(15.6,10.8,5,1.3,.4)],[rr(4,18.6,16,3,1)]]},
 mac1984:{n:'1984',real:'Macintosh · 1984',l:[[rr(5.5,19.4,13,3,1),.7],[rr(4,1.5,16,18.5,2.6)+rr(6.4,3.6,11.2,9,1.4)+rr(12.6,15.3,4.8,1.2,.6)]]},
 thinkpad:{n:'Red dot',real:'ThinkPad · 1992',l:[[rr(3,3.5,18,12.5,1)+rr(4.6,5,14.8,9.4,.5)],[rr(1,17,22,2.6,.9)+el(12,18.3,.95,.95)]]},
 macpro13:{n:'Trash can',real:'Mac Pro · 2013',l:[['M6.5 3.6A5.5 1.7 0 0 0 17.5 3.6V20.4A5.5 1.55 0 0 1 6.5 20.4Z',.78],[el(12,3.6,5.5,1.7)+el(12,3.6,2.6,.8)]]},
 spectrum:{n:'Rainbow',real:'ZX Spectrum · 1982',l:[[rr(1.5,7.5,21,10,1.6)+rr(3.5,9.4,11,1.1,.5)+rr(3.5,11.6,11,1.1,.5)+rr(5.6,13.8,8.9,1.1,.5)+[0,1,2,3].map(i=>{const x=15.1+i*1.25;return pg([[x,16.2],[x+1.65,10.8],[x+2.37,10.8],[x+.72,16.2]])}).join('')]]},
 cray1:{n:'Love seat',real:'Cray-1 · 1976',l:[[('M6 2.6V16.2A6 1.28 0 0 0 18 16.2V2.6Z')+rr(8.65,4.25,.7,11.45,.35)+rr(11.65,4.4,.7,11.3,.35)+rr(14.65,4.25,.7,11.45,.35),.78],[el(12,2.6,6,1.4)],['M3 16.2H21A1 1 0 0 1 22 17.2V19.8A2.6 2.6 0 0 1 19.4 22.4H4.6A2.6 2.6 0 0 1 2 19.8V17.2A1 1 0 0 1 3 16.2Z',.6]]},
 alto:{n:'Portrait',real:'Xerox Alto · 1973',l:[[rr(6,1.4,12,15.4,1.4)+rr(7.4,2.8,9.2,12.4,.6)],[rr(3,18.6,18,3.2,1)]]},
};
const PICKS=['imacg3','nextcube','imacg4','apple2','lisa','mac1984','thinkpad','macpro13','spectrum','cray1','alto'];
const COLORS=['5f6670','5d7d9c','8c71a8','618f78','9c7c57','9c616e','7a8c5c','5c8a8a'];
const tint=(c,dark)=>{if(c==='5f6670')return dark?'#8a929e':'#5f6670';if(!dark)return'#'+c;const n=[0,2,4].map(i=>parseInt(c.slice(i,i+2),16));return'rgb('+n.map(v=>Math.round(v*.84+255*.16)).join(',')+')'};
const markSvg=(k,c,dark)=>`<svg class="mk" viewBox="0 0 24 24" style="color:${tint(c,dark)}">${MARK[k].l.map(([d,o])=>`<path d="${d}" fill="currentColor" fill-rule="evenodd" opacity="${o||1}"/>`).join('')}</svg>`;
const ic=n=>`<span class="ic">${ICON[n]}</span>`;

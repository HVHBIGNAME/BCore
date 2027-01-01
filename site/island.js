// Render the terrain once on a low-resolution grid, then animate only the
// waterfall, chimney, stars and floating islands. No textures or WebGL needed.
export function island(canvas) {
  const width = canvas.width = 300;
  const height = canvas.height = 250;
  const view = canvas.getContext('2d');
  if (!view) return () => {};
  const land = document.createElement('canvas');
  land.width = width;
  land.height = height;
  let ctx = land.getContext('2d');
  let seed = 777;
  const random = n => Math.floor(((seed = seed * 16807 % 2147483647) / 2147483647) * n);
  function rect(x, y, w, h, color) {
    ctx.fillStyle = color;
    ctx.fillRect(Math.round(x), Math.round(y), w, h);
  }
  function glow(x, y, radius, color) {
    const fill = ctx.createRadialGradient(x, y, 0, x, y, radius);
    fill.addColorStop(0, color);
    fill.addColorStop(1, 'transparent');
    rect(x - radius, y - radius, radius * 2, radius * 2, fill);
  }
  // Top vertex of a voxel. Draw individual columns for crisp 2:1 stairs.
  function cube(x, y, size, depth, [top, left, right]) {
    for (let i = 0; i < size; i++) {
      const step = Math.floor(i / 2);
      const edge = size / 2 - step;
      rect(x - size + i, y + edge, 1, step * 2 + 1, top);
      rect(x + size - 1 - i, y + edge, 1, step * 2 + 1, top);
      rect(x - size + i, y + edge + 2 * step + 1, 1, depth, left);
      rect(x + size - 1 - i, y + edge + 2 * step + 1, 1, depth, right);
    }
  }
  const stone = [
    ['#655488','#504578','#302656'], ['#7566a3','#635487','#41356e'],
    ['#534675','#433967','#261e47'], ['#8776b5','#675790','#4b3b76']
  ];
  const grass = ['#89e9af','#39ae92','#297481'];
  const pine = [
    ['#327884','#205363','#173357'], ['#399991','#237170','#1b475d'],
    ['#4ec3a0','#218886','#1b5b69'], ['#98f6bd','#42b496','#27747c']
  ];
  function tree(x, y, s) {
    cube(x, y - 13, 4, 11, ['#ab6662','#844c55','#492e4b']);
    for (let i = 0; i < 4; i++) {
      const size = Math.max(2, 2 * Math.round(s * (1 - 0.24*i) / 2));
      cube(x, y - 11 - size - i * (s - 4), size, s - 5, pine[i]);
    }
  }
  function cabin(x, y) {
    cube(x, y - 23, 20, 15, ['#a16164','#8e4c49','#542e49']);
    for (let i = 0; i < 20; i++) {
      const offset = Math.floor(i / 2);
      for (let h = 0; h < 15; h += 4) {
        rect(x - 20 + i, y - 12 + offset + h, 1, 1, '#c27757');
        rect(x + i, y - 3 - offset + h, 1, 1, '#784256');
      }
      rect(x - 20 + i, y - 14 + offset - Math.min(i, 19 - i), 1, 2 + Math.min(i, 19 - i), '#ae5a48');
    }
    for (const [dx,dy] of [[-16,-8],[4,-3],[13,-8]]) {
      rect(x + dx - 1, y + dy - 1, 7, 8, '#4d2846');
      rect(x + dx, y + dy, 5, 6, '#ffb253');
      rect(x + dx, y + dy, 5, 3, '#ffefab');
      rect(x + dx + 2, y + dy, 1, 6, '#a15840');
      glow(x + dx + 2, y + dy + 3, 10, '#ff913d80');
    }
    rect(x - 8, y - 4, 6, 12, '#432944');
    rect(x - 7, y + 1, 1, 2, '#ffdf95');
    for (let i = -12; i < 12; i++) {
      const a = x - 10 + i;
      const b = y - 21 + Math.abs(i) + Math.floor(i / 2);
      for (let j = 0; j < 24; j++) {
        const roof = i < 0 ? ['#fe9872','#ee745f','#f78065'] : ['#b04359','#c75460','#d76061'];
        rect(a + j, b - Math.floor(j / 2), 1, 3, roof[random(3)]);
      }
      rect(a, b, 1, 3, '#612e48');
      rect(a, b, 1, 1, '#ffbb7d');
    }
    cube(x + 4, y - 36, 4, 12, stone[2]);
    cube(x + 4, y - 37, 6, 2, stone[1]);
  }
  const trees = new Map([
    ['2,4',12], ['4,2',16], ['5,5',10], ['1,7',14], ['3,8',10],
    ['4,11',8], ['9,1',12], ['11,3',14], ['12,5',10], ['12,9',8]
  ]);
  for (let x = 0; x < 14; x++) {
    for (let y = 0; y < 14; y++) {
      const r = Math.hypot(x - 6.5, y - 6.5);
      if (r > 7 + random(3) / 4) continue;
      const river = x === 6 || x === 7;
      const level = river ? 0 : 1 + Number(x < 5 && y < 9) + Number(y < 5 && x > 8);
      const u = 150 + (x - y) * 10;
      const v = 70 + (x + y) * 5 - level * 10;
      for (let z = Math.floor(7 - r * 0.85 + random(3)); z > 0; z--) {
        const material = stone[random(4)];
        cube(u, v + z * 10, 10, 10, material);
        for (let k = 0; k < 5; k++) {
          const dx = random(16) - 8;
          rect(u + dx, v + z * 10 + 11 + random(7) - Math.floor(Math.abs(dx) / 2), 2, 2, material[random(3)]);
        }
      }
      if (river) {
        cube(u, v, 10, 10, ['#48d7ef','#1c82c2','#28519c']);
        rect(u - 4 + random(5), v + 4, 5, 1, '#a5ffff');
      } else {
        cube(u, v + 3, 10, 7, ['#62455d','#995f58','#5c3c54']);
        cube(u, v, 10, 4, [random(2) ? '#71d5a3' : grass[0],grass[1],grass[2]]);
        for (let i = 0; i < 6; i++) {
          rect(u - 5 + random(10), v + 3 + random(4), 2, 1, random(2) ? '#52bc94' : '#b4f6a0');
        }
        if (!random(3)) {
          rect(u, v + 1, 1, 4, '#35876c');
          rect(u - 1, v, 3, 2, random(2) ? '#ff7d9a' : '#ffeb81');
        }
      }
    }
  }
  // Props are separate from the terrain pass so their silhouettes stay intact.
  for (const [x,y] of [[40,149],[51,155],[106,183],[148,195],[238,153],[248,148]]) {
    for (let i = 0; i < 4; i++) {
      const length = random(17)+5;
      rect(x+i*2, y, 2, length, i%2 ? '#248078' : '#319d7b');
      rect(x+i*2, y+length, 2, 2, '#60be91');
    }
  }
  for (let i = 0; i < 8; i++) {
    const x = 119 + 4*i, y = 124 + 2*i;
    for (let j = 0; j < 11; j++) {
      rect(x-j,y+Math.floor(j/2),4,4,'#65364a');
      rect(x-j,y+Math.floor(j/2),4,2,i%2 ? '#ffb477' : '#e98b59');
    }
    if (i===0 || i===7) {
      for (const dx of [0,-10]) cube(x+dx,y-6-dx/2,2,7,['#ffd899','#9f5650','#70394b']);
    }
  }
  for (let i=0; i<5; i++) {
    rect(145+i*5,146+(i%2)*2,4,2,'#d7c491');
  }
  for (const [coord, size] of trees) {
    const [x,y] = coord.split(',').map(Number);
    const level = 1 + Number(x < 5 && y < 9) + Number(y < 5 && x > 8);
    tree(150 + (x - y) * 10, 75 + (x + y) * 5 - level * 10, size);
  }
  cabin(180, 145);
  const stars = Array.from({length: 55}, () => [random(284)+8,random(218)+8,random(100)]);
  const falls = Array.from({length: 35}, () => [random(19),random(61),random(9)+2]);
  ctx = view;
  function frame(t) {
    ctx.clearRect(0, 0, width, height);
    for (const [x,y,p] of stars) {
      ctx.globalAlpha = 0.6 + 0.38 * Math.sin(t * 2 + p);
      const size = p % 6 === 0 ? 2 : 0;
      rect(x - size, y, 1 + size * 2, 1, '#e1caff');
      rect(x, y - size, 1, 1 + size * 2, '#e1caff');
    }
    ctx.globalAlpha = 1;
    glow(220, 57, 55, '#ae74ff88');
    for (let y = -25; y <= 25; y++) {
      const dx = Math.round(Math.sqrt(650 - y*y));
      rect(220 - dx, 57 + y, dx * 2, 1, `hsl(${270+y} 96% ${83-y/3}%)`);
    }
    for (const [x,y,s] of [[28,101,10],[266,156,8],[216,213,5],[49,191,4]]) {
      const v = y + Math.sin(t + x) * 4;
      cube(x,v+10,s-2,7,stone[2]);
      cube(x,v+3,s,9,stone[1]);
      cube(x,v,s,4,grass);
    }
    ctx.save();
    ctx.translate(0, Math.round(Math.sin(t * 0.9) * 3));
    ctx.drawImage(land, 0, 0);
    for (let i = 0; i < 20; i++) {
      const start = 170 + Math.floor(i/2);
      const gradient = ctx.createLinearGradient(0,start,0,start+61);
      gradient.addColorStop(0, '#9bffff');
      gradient.addColorStop(0.1, i % 5 ? '#38cfee' : '#8bf1ff');
      gradient.addColorStop(0.62, '#4385f2bf');
      gradient.addColorStop(1, '#7162fd00');
      rect(70+i,start,1,62,gradient);
    }
    for (const [x,y,h] of falls) {
      const pos = (t * 44 + y) % 61;
      ctx.globalAlpha = 1 - pos/62;
      rect(70+x,170+Math.floor(x/2)+pos,1,h,'#e1ffff');
    }
    for (let i=0; i<5; i++) {
      const p = (t * 0.27 + i/5) % 1;
      ctx.globalAlpha = (1-p)*0.7;
      const s = 3 + Math.floor(p*6);
      rect(182+12*p+Math.sin(7*p)*3,106-31*p,s,s,'#e9ccff');
    }
    ctx.restore();
  }
  let playing = false, visible = true, elapsed = 0, last = 0, id;
  function animate(now) {
    if (now - last >= 1000/24) {
      elapsed += Math.min(100, now-last)/1000;
      frame(elapsed);
      last = now;
    }
    id = requestAnimationFrame(animate);
  }
  function update() {
    cancelAnimationFrame(id);
    if (playing && visible && !document.hidden) id = requestAnimationFrame(animate);
  }
  frame(0);
  document.addEventListener('visibilitychange', update);
  new IntersectionObserver(([entry]) => { visible = entry.isIntersecting; update(); }).observe(canvas);
  return enabled => { playing = enabled; update(); };
}

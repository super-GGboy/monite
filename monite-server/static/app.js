const MAX = 60;
const S = { servers:{}, sel:null, hist:{}, charts:{}, termId:null, termBuf:'', term:null, ws:null, tokens:[] };
const $ = (s) => document.querySelector(s);

function connect() {
  const p = location.protocol === 'https:' ? 'wss:' : 'ws:';
  S.ws = new WebSocket(`${p}//${location.host}/ws/dashboard`);
  S.ws.onopen = () => { $('#h-dot').className = 'h-dot on'; $('#h-status').textContent = I18N.t('connected'); };
  S.ws.onclose = () => { $('#h-dot').className = 'h-dot'; $('#h-status').textContent = I18N.t('disconnected'); setTimeout(connect, 3000); };
  S.ws.onmessage = (e) => {
    try { const m = JSON.parse(e.data);
      if (m.type === 'AgentsList') onAgents(m.data);
      else if (m.type === 'MetricsUpdate') onMetrics(m.data);
      else if (m.type === 'TerminalOutput') onTermOut(m.data);
      else if (m.type === 'TokenCreated') onTokenCreated(m.data);
      else if (m.type === 'TokenList') onTokenList(m.data);
      else if (m.type === 'LoginOk') onLoginOk(m.data);
      else if (m.type === 'LoginFailed') onLoginFailed();
      else if (m.type === 'AuthRequired') onAuthRequired();
      else if (m.type === 'PasswordChanged') onChangePassword(m.data);
    } catch(err) {}
  };
}

function onAgents(list) { const map = {}; list.forEach(i => map[i.id] = i); S.servers = map; renderAll(); }
function onMetrics(list) {
  list.forEach(m => {
    if (!S.hist[m.server_id]) S.hist[m.server_id] = { cpu:[], mem:[], rx:[], tx:[] };
    const h = S.hist[m.server_id];
    h.cpu.push(m.cpu.usage_percent); h.mem.push(m.memory.usage_percent);
    h.rx.push(m.networks.reduce((s,n)=>s+n.rx_rate,0)); h.tx.push(m.networks.reduce((s,n)=>s+n.tx_rate,0));
    for (const k of ['cpu','mem','rx','tx']) if (h[k].length > MAX) h[k] = h[k].slice(-MAX);
    S.servers[m.server_id] = S.servers[m.server_id] || { id:m.server_id,hostname:m.server_id,os:'',kernel_version:'',cpu_model:'',cpu_cores:0,total_memory:0 };
    S.servers[m.server_id]._m = m;
  });
  renderAll(); if (S.sel) updateDetail(S.sel);
}

function renderAll() { renderCards(); renderCount(); if (S.sel) updateDetail(S.sel); }
function renderCount() { const n = Object.keys(S.servers).length; $('#h-count').textContent = n > 0 ? `${n} server${n>1?'s':''}` : ''; }

function renderCards() {
  const ids = Object.keys(S.servers);
  if (!ids.length) {
    $('#card-grid').innerHTML = '<div class="empty-card"><div class="ec-icon">&#9881;</div><div class="ec-title">'+I18N.t('noServer')+'</div><div class="ec-hint">'+I18N.t('noServerHint')+'</div></div>';
    return;
  }
  $('#card-grid').innerHTML = ids.map(id => {
    const info = S.servers[id], m = info._m, sel = id === S.sel ? ' sel' : '';
    if (!m) return '<div class="card'+sel+'" data-id="'+id+'"><div class="card-top"><span class="card-name">'+esc(info.hostname)+'</span><button class="term-btn" data-term="'+id+'">&gt;_</button><span class="card-tag">'+info.os+'</span></div><div class="card-rows"><div style="color:var(--muted);font-size:11px">connecting...</div></div></div>';
    const rx = m.networks.reduce((s,n)=>s+n.rx_rate,0), tx = m.networks.reduce((s,n)=>s+n.tx_rate,0);
    return '<div class="card'+sel+'" data-id="'+id+'"><div class="card-top"><span class="card-name">'+esc(info.hostname)+'</span><button class="term-btn" data-term="'+id+'">&gt;_</button><span class="card-tag">'+info.cpu_cores+'C '+I18N.B(info.total_memory)+'B</span></div><div class="card-rows"><div class="card-row"><div class="card-bar-wrap"><div class="card-bar-fill" style="width:'+m.cpu.usage_percent.toFixed(0)+'%;background:'+barColor(m.cpu.usage_percent)+'"></div></div><span class="card-val">'+I18N.Pct(m.cpu.usage_percent)+'</span></div><div class="card-row"><div class="card-bar-wrap"><div class="card-bar-fill" style="width:'+m.memory.usage_percent.toFixed(0)+'%;background:'+barColor(m.memory.usage_percent)+'"></div></div><span class="card-val">'+I18N.Pct(m.memory.usage_percent)+'</span></div></div><div class="card-net"><div class="cn-item"><span class="cn-dir">'+I18N.t('netRx')+'</span><span class="cn-val cn-down">'+I18N.B(rx)+'/s</span></div><div class="cn-item"><span class="cn-dir">'+I18N.t('netTx')+'</span><span class="cn-val cn-up">'+I18N.B(tx)+'/s</span></div></div></div>';
  }).join('');
  document.querySelectorAll('.card').forEach(el => el.addEventListener('click', (e) => { if (e.target.classList.contains('term-btn')) return; openDetail(el.dataset.id); }));
  document.querySelectorAll('.term-btn').forEach(el => el.addEventListener('click', (e) => { e.stopPropagation(); openTerm(el.dataset.term); }));
}

function openTerm(serverId) { if (!requireAdmin()) return; closeTerm(); S.termId = serverId; S.termBuf = ''; const info = S.servers[serverId]; $('#term-title').textContent = 'Terminal '+ (info&&info.hostname||serverId); $('#term-overlay').classList.add('show'); const tc = $('#term-container'); tc.innerHTML = ''; if (typeof Terminal === 'undefined') { tc.innerHTML = '<div style="color:red;padding:20px">xterm.js not loaded</div>'; return; } S.term = new Terminal({ cursorBlink:true,fontSize:14,fontFamily:'Cascadia Code,Fira Code,JetBrains Mono,Consolas,monospace',theme:{background:'#0d0e12',foreground:'#c8ccd4',cursor:'#4f8af9'},cols:110,rows:32 }); S.term.open(tc); S.term.writeln('Connected to '+(info&&info.hostname||serverId)); S.term.writeln('Type command, Enter to run. "exit" to close.\r\n'); S.term.write('\x1b[33m>\x1b[0m ');
  S.term.onData((data) => { if (!S.term) return; for (const ch of data) { if (ch === '\r') { const cmd = S.termBuf.trim(); S.term.write('\r\n'); S.termBuf = ''; if (cmd === 'exit' || cmd === 'quit') { closeTerm(); return; } if (cmd) sendTermCmd(cmd); else S.term.write('\x1b[33m>\x1b[0m '); } else if (ch === '\x7f') { if (S.termBuf.length > 0) { S.termBuf = S.termBuf.slice(0, -1); S.term.write('\b \b'); } } else if (ch >= ' ') { S.termBuf += ch; S.term.write(ch); } } });
  S.term.textarea.addEventListener('paste', (e) => { const text = e.clipboardData&&e.clipboardData.getData('text')||''; if (text && S.term) { S.termBuf += text; S.term.write(text); } e.preventDefault(); });
  setTimeout(() => { if (S.term) S.term.focus(); }, 200); tc.addEventListener('click', () => { if (S.term) S.term.focus(); });
}
function sendTermCmd(cmd) { if (!S.ws || S.ws.readyState !== WebSocket.OPEN) return; S.ws.send(JSON.stringify({ server_id: S.termId, command: cmd, session: S.session })); }
function onTermOut(data) { if (!S.term || !S.termId || data.server_id !== S.termId) return; S.term.write(data.output || ''); S.term.write('\x1b[33m>\x1b[0m '); }
function closeTerm() { if (S.term) { try { S.term.dispose(); } catch(_) {} S.term = null; } S.termId = null; S.termBuf = ''; $('#term-overlay').classList.remove('show'); }
$('#term-close').addEventListener('click', closeTerm);
$('#term-overlay').addEventListener('click', (e) => { if (e.target === $('#term-overlay')) closeTerm(); });

function openAdmin() { if (!requireAdmin()) return; $('#admin-overlay').classList.add('show'); renderTokens(); renderConnected(); }
function closeAdmin() { $('#admin-overlay').classList.remove('show'); }
$('#admin-btn').addEventListener('click', openAdmin);
$('#admin-close').addEventListener('click', closeAdmin);
$('#admin-overlay').addEventListener('click', (e) => { if (e.target === $('#admin-overlay')) closeAdmin(); });
$('#create-token-btn').addEventListener('click', () => { const name = $('#new-server-name').value.trim(); if (!name || !S.ws || S.ws.readyState !== WebSocket.OPEN) return; S.ws.send(JSON.stringify({ action:'create_token', name, server_host: location.hostname, server_port: location.port||8080, session: S.session })); $('#new-server-name').value = ''; });
function onTokenCreated(data) { const el = $('#deploy-result'); el.innerHTML = '<div class="deploy-box"><div style="color:var(--dim);font-size:11px;margin-bottom:6px">Run on target server:</div><div class="deploy-cmd">'+esc(data.deploy_cmd)+'</div><button class="copy-btn" data-cmd="'+esc(data.deploy_cmd)+'">Copy</button></div>'; el.querySelector('.copy-btn').addEventListener('click', function() { navigator.clipboard.writeText(this.dataset.cmd).then(() => { this.textContent = 'Copied!'; setTimeout(() => this.textContent = 'Copy', 2000); }); }); }
function onTokenList(list) { S.tokens = list||[]; renderTokens(); }
function renderConnected() { const el = $('#connected-list'); const ids = Object.keys(S.servers); if (!ids.length) { el.innerHTML = '<div style="color:var(--muted);font-size:12px;padding:8px">No connections</div>'; return; } el.innerHTML = ids.map(id => { const info = S.servers[id]; return '<div class="token-row"><span class="tk-name">'+esc(info.hostname)+'</span><span class="tk-token" style="color:var(--green)">Online</span></div>'; }).join(''); }
function renderTokens() { const el = $('#token-list'); if (!S.tokens.length) { el.innerHTML = '<div style="color:var(--muted);font-size:12px;padding:8px">No tokens</div>'; return; } el.innerHTML = S.tokens.map(t => '<div class="token-row"><span class="tk-name">'+esc(t.name)+'</span><span class="tk-token">'+esc(t.token.substring(0,8))+'...</span><button class="tk-copy" data-tk="'+esc(t.token)+'">Copy</button><button class="tk-revoke" data-tk="'+esc(t.token)+'">Revoke</button></div>').join(''); el.querySelectorAll('.tk-copy').forEach(b => b.addEventListener('click', function() { navigator.clipboard.writeText(this.dataset.tk); this.textContent = 'Copied'; setTimeout(() => this.textContent = 'Copy', 2000); })); el.querySelectorAll('.tk-revoke').forEach(b => b.addEventListener('click', function() { if (S.ws) S.ws.send(JSON.stringify({ action:'revoke_token', token:this.dataset.tk, session: S.session })); })); }

function showPwModal() { $('#pw-overlay').classList.remove('hidden'); }
function hidePwModal() { $('#pw-overlay').classList.add('hidden'); $('#pw-result').textContent=''; }
$('#pw-btn').addEventListener('click', showPwModal);
$('#pw-cancel').addEventListener('click', hidePwModal);
$('#pw-overlay').addEventListener('click', (e) => { if (e.target===$('#pw-overlay')) hidePwModal(); });
$('#pw-submit').addEventListener('click', () => { const o=$('#old-pw').value.trim(); const n=$('#new-pw').value.trim(); if (!o||!n) return; if (S.ws&&S.ws.readyState===WebSocket.OPEN) { S.ws.send(JSON.stringify({action:'change_password',old_password:o,new_password:n,session:S.session})); $('#old-pw').value='';$('#new-pw').value=''; } });
function onChangePassword(data) { const e=$('#pw-result'); e.textContent=data.msg; e.style.color=data.ok?'var(--green)':'var(--red)'; if (data.ok) { S.admin=false; S.session=null; updateAuthUI(); hidePwModal(); } }

function openDetail(id) { if (!requireAdmin()) return; S.sel = id; renderCards(); const info = S.servers[id]; $('#detail-name').textContent = info&&info.hostname||id; $('#detail-wrap').classList.add('show'); $('#detail-body').innerHTML = '<div class="chart-card"><h4>'+I18N.t('cpuUsage')+'<span class="cc-badge" id="db-cpu"></span></h4><div class="chart-wrap"><canvas id="cpu-chart"></canvas></div></div><div class="chart-card"><h4>'+I18N.t('memUsage')+'<span class="cc-badge" id="db-mem"></span></h4><div class="chart-wrap"><canvas id="mem-chart"></canvas></div></div><div class="chart-card"><h4>'+I18N.t('netChart')+'<span class="cc-badge" id="db-net"></span></h4><div class="chart-wrap"><canvas id="net-chart"></canvas></div></div><div class="chart-card"><h4>'+I18N.t('diskUsage')+'</h4><div id="disk-div"></div></div><div class="chart-card"><h4>'+I18N.t('sysLoad')+'</h4><div id="load-div"></div></div><div class="chart-card"><h4>System Info</h4><div id="sysinfo-div"></div></div><div class="chart-card"><h4>Network & Health</h4><div id="health-div"></div></div><div class="chart-card"><h4>'+I18N.t('topCpu')+'</h4><div id="pcpu-div" class="info-list"></div></div><div class="chart-card"><h4>'+I18N.t('topMem')+'</h4><div id="pmem-div" class="info-list"></div></div><div class="chart-card"><h4>'+I18N.t('gpu')+'</h4><div id="gpu-div"></div></div>'; destroyCharts(); initCharts(id); updateDetail(id); }
$('#detail-close').addEventListener('click', () => { S.sel = null; $('#detail-wrap').classList.remove('show'); destroyCharts(); renderCards(); });
function closeDetail() { S.sel = null; $('#detail-wrap').classList.remove('show'); destroyCharts(); }

function initCharts(id) { const h = S.hist[id]; if (!h) return; const labels = h.cpu.map((_,i)=>i); S.charts.cpu = mkLine('cpu-chart',labels,[{d:h.cpu,c:'#4f8af9'}]); S.charts.mem = mkLine('mem-chart',labels,[{d:h.mem,c:'#8b5cf6'}]); S.charts.net = mkLine('net-chart',labels,[{d:h.rx,l:I18N.t('netRx'),c:'#2ac5c5'},{d:h.tx,l:I18N.t('netTx'),c:'#3ecf8e'}]); }
function mkLine(cid,labels,ds) { const ctx = document.getElementById(cid); if (!ctx) return null; return new Chart(ctx,{type:'line',data:{labels,datasets:ds.map(d=>({label:d.l||'',data:d.d,borderColor:d.c,backgroundColor:d.c+'18',borderWidth:1.5,fill:true,tension:.3,pointRadius:0}))},options:{responsive:true,maintainAspectRatio:false,animation:false,scales:{x:{display:false},y:{ticks:{color:'#444a58',maxTicksLimit:4,callback:v=>cid==='net-chart'?I18N.B(v)+'/s':v+'%'},grid:{color:'#1e2230'}}},plugins:{legend:{labels:{color:'#6e7380',boxWidth:8,padding:10,font:{size:10}}}}}}); }
function destroyCharts() { Object.values(S.charts).forEach(c=>c&&c.destroy()); S.charts = {}; }

function updateDetail(id) { if (id !== S.sel) return; const m = S.servers[id]&&S.servers[id]._m, h = S.hist[id]; if (!m||!h) return; if (S.charts.cpu){S.charts.cpu.data.datasets[0].data=h.cpu;S.charts.cpu.update('none');} if (S.charts.mem){S.charts.mem.data.datasets[0].data=h.mem;S.charts.mem.update('none');} if (S.charts.net){S.charts.net.data.datasets[0].data=h.rx;S.charts.net.data.datasets[1].data=h.tx;S.charts.net.update('none');} const e=function(s){return document.getElementById(s);}; const rb=m.networks.reduce((s,n)=>s+n.rx_rate,0),tb=m.networks.reduce((s,n)=>s+n.tx_rate,0); if (e('db-cpu'))e('db-cpu').textContent=I18N.Pct(m.cpu.usage_percent); if (e('db-mem'))e('db-mem').textContent=I18N.Pct(m.memory.usage_percent); if (e('db-net'))e('db-net').textContent=I18N.t('netRx')+' '+I18N.B(rb)+'/s  '+I18N.t('netTx')+' '+I18N.B(tb)+'/s';
  if (e('disk-div')) e('disk-div').innerHTML = m.disks.map(d => { const p=d.usage_percent.toFixed(1),c=p>90?'var(--red)':p>70?'var(--yellow)':'var(--green)'; return '<div class="disk-row"><div class="dk-head"><span class="dk-path">'+esc(d.mount_point)+'</span><span class="dk-pct" style="color:'+c+'">'+p+'%</span></div><div class="disk-bar-bg"><div class="disk-bar-fill" style="width:'+p+'%;background:'+c+'"></div></div><div class="dk-stats">'+I18N.B(d.used)+' / '+I18N.B(d.total)+'</div></div>'; }).join('');
  if (e('load-div')) e('load-div').innerHTML = '<div class="info-list"><div class="info-row"><span class="il-key">'+I18N.t('load1')+' / 5 / 15</span><span class="il-val">'+m.load.load1.toFixed(2)+' / '+m.load.load5.toFixed(2)+' / '+m.load.load15.toFixed(2)+'</span></div><div class="info-row"><span class="il-key">'+I18N.t('uptime')+'</span><span class="il-val">'+I18N.U(m.load.uptime_secs)+'</span></div><div class="info-row"><span class="il-key">'+I18N.t('proc')+'</span><span class="il-val">'+m.processes.total_count+'</span></div></div>';
  if (e('pcpu-div')) e('pcpu-div').innerHTML = m.processes.top_by_cpu.map(p => '<div class="info-row"><span class="il-key" title="'+esc(p.name)+'">'+esc(p.name)+'</span><span class="il-val">'+I18N.Pct(p.cpu_percent)+'</span></div>').join('');
  if (e('pmem-div')) e('pmem-div').innerHTML = m.processes.top_by_memory.map(p => '<div class="info-row"><span class="il-key" title="'+esc(p.name)+'">'+esc(p.name)+'</span><span class="il-val">'+I18N.B(p.memory_bytes)+'</span></div>').join('');
  const g = e('gpu-div'); if (g && m.gpu && m.gpu.length) { g.innerHTML = m.gpu.map(gp => '<div class="info-row"><span class="il-key">'+esc(gp.name)+'</span><span class="il-val">'+I18N.t('gpuUtil')+' '+gp.utilization_percent+'% '+I18N.t('vram')+' '+I18N.B(gp.memory_used)+'/'+I18N.B(gp.memory_total)+' '+gp.temperature+'C</span></div>').join(''); } else if (g) { g.innerHTML = '<div class="info-row"><span class="il-key">--</span></div>'; }
  const info = S.servers[id]; if (e('sysinfo-div') && info) { e('sysinfo-div').innerHTML = '<div class="info-list"><div class="info-row"><span class="il-key">OS</span><span class="il-val">'+esc(info.os)+'</span></div><div class="info-row"><span class="il-key">Kernel</span><span class="il-val">'+esc(info.kernel_version||'')+'</span></div><div class="info-row"><span class="il-key">CPU</span><span class="il-val">'+esc(info.cpu_model||'')+' ('+info.cpu_cores+' cores)</span></div><div class="info-row"><span class="il-key">Memory</span><span class="il-val">'+I18N.B(info.total_memory)+'B</span></div></div>'; }
  if (e('health-div')) { const hc = m.health || {}; const ips = info&&info.ips||[]; const firstSeen = hc.first_seen ? new Date(hc.first_seen * 1000).toLocaleString() : '--'; const lastSeen = hc.last_seen ? new Date(hc.last_seen * 1000).toLocaleString() : '--'; const uptime = hc.total_uptime_secs ? I18N.U(hc.total_uptime_secs) : '--'; const dc = hc.disconnect_count || 0; const healthPct = (hc.first_seen && hc.total_uptime_secs!==undefined) ? Math.min(100, (hc.total_uptime_secs / (Math.max(1, Date.now()/1000 - hc.first_seen)) * 100)).toFixed(1) : null; const barW = healthPct ? Math.max(2, healthPct) : 0; let ipHtml = ips.length ? ips.map(ip => '<div class="info-row"><span class="il-key">IP</span><span class="il-val">'+esc(ip)+'</span></div>').join('') : '<div class="info-row"><span class="il-key">IP</span><span class="il-val">--</span></div>'; e('health-div').innerHTML = '<div class="info-list"><div class="info-row"><span class="il-key">Status</span><span class="il-val" style="color:'+(hc.last_seen>0?'var(--green)':'var(--red)')+'">'+(hc.last_seen>0?'Online':'Offline')+'</span></div><div class="info-row"><span class="il-key">Online Rate</span><span class="il-val">'+(healthPct!==null?healthPct+'%':'--')+'</span></div><div style="height:6px;background:var(--border);border-radius:3px;margin:6px 0;overflow:hidden"><div style="height:100%;width:'+barW+'%;background:'+(healthPct&&healthPct>90?'var(--green)':healthPct&&healthPct>70?'var(--yellow)':'var(--red)')+';border-radius:3px"></div></div><div class="info-row"><span class="il-key">Uptime</span><span class="il-val">'+uptime+'</span></div><div class="info-row"><span class="il-key">Disconnects</span><span class="il-val">'+dc+'</span></div><div class="info-row"><span class="il-key">First Seen</span><span class="il-val">'+firstSeen+'</span></div>'+ipHtml+'</div>'; }
  const nTotalRx=m.networks.reduce((s,n)=>s+n.total_rx,0),nTotalTx=m.networks.reduce((s,n)=>s+n.total_tx,0); const nc=document.getElementById('disk-div'); if (nc) { const ex=document.getElementById('net-total-row'); if (ex) ex.remove(); const el=document.createElement('div'); el.id='net-total-row'; el.className='net-total'; el.innerHTML=I18N.t('netTotal')+': '+I18N.t('netRx')+' '+I18N.B(nTotalRx)+' '+I18N.t('netTx')+' '+I18N.B(nTotalTx); nc.parentNode.appendChild(el); }
}

function esc(s) { const d = document.createElement('div'); d.textContent = s; return d.innerHTML; }
function barColor(v) { return v > 90 ? 'var(--red)' : v > 70 ? 'var(--yellow)' : 'var(--green)'; }
function requireAdmin() { if (!S.admin) { showLogin(); return false; } return true; }

function showLogin() { $('#login-overlay').classList.remove('hidden'); setTimeout(() => $('#login-password').focus(), 100); }
function hideLogin() { $('#login-overlay').classList.add('hidden'); $('#login-error').style.display = 'none'; }
function onLoginOk(data) { S.session = data.session; S.admin = true; hideLogin(); updateAuthUI(); }
function onLoginFailed() { $('#login-error').style.display = 'block'; }
function onAuthRequired() { S.admin = false; S.session = null; updateAuthUI(); showLogin(); }
function updateAuthUI() { $('#admin-btn').style.display = S.admin ? '' : 'none'; $('#pw-btn').style.display = S.admin ? '' : 'none'; $('#login-btn').textContent = S.admin ? 'Logout' : 'Admin Login'; $('#login-btn').style.borderColor = S.admin ? 'var(--border)' : 'var(--accent)'; $('#login-btn').style.color = S.admin ? 'var(--dim)' : 'var(--accent)'; }
$('#login-btn').addEventListener('click', () => { if (S.admin) { S.admin = false; S.session = null; updateAuthUI(); closeDetail(); closeTerm(); } else showLogin(); });
$('#login-submit').addEventListener('click', () => { const pw = $('#login-password').value.trim(); if (!pw) return; if (!S.ws || S.ws.readyState !== WebSocket.OPEN) { $('#login-error').textContent = 'WebSocket not connected'; $('#login-error').style.display = 'block'; return; } S.ws.send(JSON.stringify({ action: 'login', password: pw })); $('#login-password').value = ''; });
$('#login-cancel').addEventListener('click', hideLogin);
$('#login-password').addEventListener('keydown', (e) => { if (e.key === 'Enter') $('#login-submit').click(); });

function applyLang() { document.title = I18N.t('title'); $('#lang-btn').textContent = I18N.t('switch'); renderAll(); if (S.sel) { const id=S.sel; S.sel=null; openDetail(id); } }
$('#lang-btn').addEventListener('click', () => { I18N.toggle(); applyLang(); });
document.addEventListener('keydown', (e) => { if (e.key==='Escape') { if (S.termId) closeTerm(); else if (S.sel) { S.sel=null; $('#detail-wrap').classList.remove('show'); destroyCharts(); renderCards(); } } });
applyLang(); connect();

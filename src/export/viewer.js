'use strict';
(() => {
  const $ = id => document.getElementById(id);
  const data = JSON.parse($('evidence').textContent);
  const base = data.clean[data.base];
  const cases = data.cases;
  const trials = cases.flatMap(c => c.trials);
  const runs = [...data.clean, ...trials.map(t => t.run)];
  const count = delivery => trials.filter(t => t.run.delivery === delivery).length;
  const ms = n => n.toLocaleString('en-US') + ' ms';
  const date = n => n ? new Date(n).toLocaleString('en-GB', {dateStyle:'medium',timeStyle:'medium'}) : 'Time unavailable';
  const faultName = kind => ({
    missing:'Missing file', denied:'Permission denied', unset:'Missing variable',
    reset:'Connection reset', without:'Removed input', memory:'Memory limit'
  })[kind] || pretty(kind);
  const pretty = s => s.replace(/[-_]/g,' ').replace(/^./, c => c.toUpperCase()).replace('Http 503','HTTP 503');
  const delivery = {
    baseline:'Baseline', injected:'Injected', condition_applied:'Condition applied',
    delay_started:'Delay unfinished', missed:'Missed'
  };
  const icons = {
    failed:'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M9 9l6 6M15 9l-6 6',
    handled:'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M7 12l3 3 6-6',
    inconclusive:'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 7v5m0 4h.01',
    all:'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
    trials:'M14 2 4 14h7l-1 8 10-12h-7z',
    experiments:'M8 3h8M10 3v7L4 19q-1 2 2 2h12q3 0 2-2l-6-9V3M8 14h8',
    timeline:'M3 4v16M7 6h6M10 12h11M7 18h10',
    history:'M3 5v5h5M3 10a9 9 0 1 1 2 8M12 7v5l3 2',
    search:'M18 10a8 8 0 1 1-16 0 8 8 0 1 1 16 0M16 16l6 6',
    copy:'M9 9h12v12H9zM15 6V3H3v12h3',
    terminal:'M4 5l7 7-7 7M12 19h8',
    theme:'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 2v20M8 4v16M5 6v12',
    arrow:'M5 12h14M13 6l6 6-6 6'
  };
  // No evidence is interpreted as markup or evaluated as JavaScript.
  function el(tag, cls='', ...children) {
    const node = document.createElement(tag);
    if (cls) node.className = cls;
    node.append(...children);
    return node;
  }
  function icon(key,cls='',size=16) {
    const ns='http://www.w3.org/2000/svg';
    const svg=document.createElementNS(ns,'svg'), path=document.createElementNS(ns,'path');
    for (const [k,v] of Object.entries({width:size,height:size,viewBox:'0 0 24 24',fill:'none',
      stroke:'currentColor','stroke-width':1.8,'stroke-linecap':'round','stroke-linejoin':'round',
      'aria-hidden':true,class:cls})) svg.setAttribute(k,v);
    path.setAttribute('d',icons[key]);
    svg.append(path);
    return svg;
  }
  function button(cls,fn,...content) {
    const b=el('button',cls,...content);
    b.addEventListener('click',fn);
    return b;
  }
  const pressed = (b,active) => b.setAttribute('aria-pressed',String(active));
  const pill = (key,label=pretty(key)) => el('span','pill '+key,icon(key,'',14),label);
  const note = (text,cls='') => el('div','note wraptext '+cls,text);
  const empty = (title,info) => el('div','empty',el('h3','',title),el('p','',info));
  const fact = (name,value,cls='') => el('div','fact '+cls,el('span','eyebrow',name),value);
  const exit = r => r.timeout ? 'Timeout' : r.signal!==null ? 'Signal '+r.signal : String(r.exit??'Unknown');
  const table = (labels,rows) => el('table','',
    el('thead','',el('tr','',...labels.map(label=>el('th','',label)))),
    el('tbody','',...rows.map(row=>el('tr','',...row.map(value=>el('td','',value))))));
  const expand = (title,detail) => el('details','',el('summary','',title),detail);
  const digest = (hash,missing='Unavailable') => hash
    ? expand(hash.slice(0,12)+'…',el('code','',hash)) : el('span','muted',missing);
  const own = (map,k) => Object.hasOwn(map||{},k) ? map[k] : undefined;
  const entries = o => Object.entries(o||{});
  const total = runs.reduce((n,r)=>n+r.duration,0);
  let page='experiments',filter='all',query='',selected=cases.find(c=>c.verdict==='failed')||cases[0];
  let trialNo=selected?.selected, detail='State diff';
  const caption={test:'Experiment report',verify:'Verification report',replay:'Replay report','baseline-error':'Baseline error'};
  $('title').textContent=caption[data.source];
  document.title=caption[data.source]+' · Fail Anything';
  $('version').textContent='v'+data.version;
  $('stamp').textContent=date(data.started);
  $('theme').append(icon('theme'));
  $('theme').onclick=()=>document.documentElement.classList.toggle('light');
  const runtime=data.runtime?.split(' (')[0].replace(/^cpython /,'CPython ').replace(/^node /,'Node.js ');
  $('metadata').append(...[runtime||pretty(data.adapter)+' mode',data.platform,
    ...(data.isolation?[data.isolation]:[]),
    data.clean.length+' baseline runs',ms(total)+' execution time'].map(v=>el('span','',v)));
  const stable=base.clean && data.stable && data.matches!==false;
  $('health').append(pill(stable?'handled':'inconclusive',!base.clean?'Invalid baseline':
    data.matches===false?'Baseline mismatch':stable?'Stable baseline':'Unstable baseline'));
  if (!stable) $('warning').append(note(data.issues.join(' · ')||
    (data.matches===false?'The saved baseline or environment differs. Verification cannot pass.':
    'The baseline was incomplete. Review the clean runs in Timeline.'),'warn'));
  if (data.overflow) $('warning').append(note('Trace limit reached. Only the first 1,024 operations were recorded.','warn'));
  $('coverage').textContent='Injected '+count('injected')+' · Conditions applied '+count('condition_applied')+
    ' · Missed '+count('missed')+' · Unfinished delays '+count('delay_started');
  const filters = new Map(), tabs = new Map();
  for (const key of ['all','failed','handled','inconclusive']) {
    const label=key==='all'?'All cases':pretty(key);
    const b=button('stat',()=>{
      filter=key;query='';selected=matches()[0];trialNo=selected?.selected;detail='State diff';
      show('experiments');
    },el('div','stat-label',icon(key,key==='all'?'blue':key),label),
      el('strong',key,String(key==='all'?cases.length:data.summary[key])));
    filters.set(key,b);$('metrics').append(b);
  }
  const injections=el('div','stat',el('div','stat-label',icon('trials','blue'),'Confirmed injections'),
    el('strong','',String(count('injected')),el('small','',' / '+trials.length+' trials')));
  injections.title='Confirmed hook deliveries. Process conditions are counted separately.';
  $('metrics').append(injections);
  for (const [key,label,n] of [['experiments','Experiments',cases.length],['timeline','Timeline',runs.length],
    ['history','Verification',data.history.length]]) {
    const b=button('tab',()=>show(key),icon(key),label,el('span','counter',String(n)));
    tabs.set(key,b);$('tabs').append(b);
  }

  function show(next) {
    page=next;
    tabs.forEach((b,k)=>pressed(b,k===page));
    filters.forEach((b,k)=>pressed(b,page==='experiments'&&k===filter));
    $('view').replaceChildren();
    if (page==='experiments') experiments();
    else if (page==='timeline') timeline();
    else historyView();
  }
  function matches() {
    return cases.filter(c=>(filter==='all'||c.verdict===filter) &&
      ['#'+c.id,c.fault.kind,faultName(c.fault.kind),c.fault.site.op,c.fault.site.target,c.verdict,
        ...c.trials.flatMap(t=>[t.reason,...t.run.exceptions])].join(' ').toLowerCase().includes(query.toLowerCase().trim()));
  }
  function experiments() {
    if (!cases.length) {
      const panel=el('section','panel padded');
      if (!base.clean) {
        panel.append(el('h2','','Baseline evidence'),...alerts(base),output(base));
      } else panel.append(empty('No matching experiments','Check the fault filters and observed operations. No recovery was verified.'));
      $('view').append(panel);return;
    }
    const input=el('input');input.type='search';input.placeholder='Search faults or targets';input.value=query;
    input.setAttribute('aria-label','Search faults or targets');
    input.oninput=()=>{query=input.value;listCases();};
    const list=el('div');list.id='list';
    const panel=el('section','panel padded');panel.id='detail';panel.setAttribute('aria-label','Selected experiment');
    $('view').append(el('div','grid',el('aside','panel',el('div','search',icon('search'),input),list),panel));
    listCases();
  }
  function listCases() {
    const choices=matches(),list=$('list');
    if (!choices.includes(selected)) {selected=choices[0];trialNo=selected?.selected;}
    list.replaceChildren();
    if (!choices.length) {
      list.append(empty('No cases found','Try another search or outcome.'));
      $('detail').replaceChildren(empty('No selection','Select All cases to reset the filters.'));
      return;
    }
    for (const c of choices) {
      const site=c.fault.site;
      const b=button('case',()=>{
        selected=c;trialNo=c.selected;detail='State diff';
        for(const row of list.children)pressed(row,row===b);
        inspect();
      },icon(c.verdict,c.verdict,17),el('div','',el('b','',faultName(c.fault.kind)),
        el('span','filename',site.target)),el('span','id','#'+c.id));
      b.title=pretty(c.verdict)+' · '+site.target;
      b.setAttribute('aria-label','#'+c.id+' '+pretty(c.verdict)+' '+c.fault.kind+' '+site.target);
      pressed(b,c===selected);list.append(b);
      if (c===selected) list.scrollTop=Math.max(0,b.offsetTop-list.firstChild.offsetTop-list.clientHeight/2);
    }
    inspect();
  }
  function command(text) {
    const code=el('code','',text);
    const copy=button('btn',async()=>{
      try{
        await navigator.clipboard.writeText(text);
        copy.replaceChildren(icon('handled','good'),'Copied');
      }catch{
        const range=document.createRange();range.selectNodeContents(code);
        const selection=window.getSelection();selection.removeAllRanges();selection.addRange(range);
        copy.textContent='Press Ctrl/Cmd+C';
      }
      setTimeout(()=>copy.replaceChildren(icon('copy'),'Copy'),2000);
    },icon('copy'),'Copy');
    copy.setAttribute('aria-label','Copy replay command');
    return el('div','command',icon('terminal','good'),code,copy);
  }
  function alerts(run) {
    const result=[];
    if (run.exceptions.length) result.push(note('Uncaught · '+run.exceptions.join(', '),'bad'));
    if (run.timeout) result.push(note('The process exceeded its deadline.','bad'));
    if (!run.ready) result.push(note('Adapter startup was not confirmed.','warn'));
    if (run.delivery==='condition_applied') result.push(note('The process condition was applied. Use of the affected dependency was not observed.'));
    if (run.delivery==='missed'||run.delivery==='delay_started') result.push(note('Delivery was not confirmed. This trial cannot establish recovery.','warn'));
    if (run.truncated||run.nonUtf8) result.push(note('Output capture was truncated or contained invalid UTF-8.','warn'));
    return result;
  }
  function inspect() {
    const c=selected;
    const trial=c.trials.find(t=>t.number===trialNo)||c.trials[0],run=trial.run,site=c.fault.site;
    const header=el('div','row',el('span','id','#'+c.id),el('h2','',faultName(c.fault.kind)),pill(trial.verdict));
    if(c.trials.length>1){
      const pick=el('select');pick.setAttribute('aria-label','Trial');
      for(const t of c.trials)pick.add(new Option('Trial '+t.number+' · '+pretty(t.verdict),String(t.number)));
      pick.value=String(trial.number);pick.onchange=()=>{trialNo=Number(pick.value);inspect();$('detail').querySelector('select').focus();};
      header.append(el('div','segment',pick));
    }
    const delta=run.duration-base.duration;
    const panel=$('detail');
    panel.replaceChildren(header,
      el('div','meta',el('span','',site.op),icon('arrow','',13),el('span','',site.target),
        el('span','','· occurrence '+site.occurrence+(c.fault.value!=null?' · '+c.fault.value+(c.fault.kind==='delay'?' ms':' MiB'):''))),
      el('div','reason '+trial.verdict,trial.reason.replace(/^./, c=>c.toUpperCase())),
      el('div','facts',fact('Delivery',delivery[run.delivery],run.delivery==='injected'?'good':''),
        fact('Exit code',exit(run)),fact('Duration',ms(run.duration)),fact('vs baseline',(delta>0?'+':'')+ms(delta))));
    if(c.mixed) panel.append(note('Mixed outcomes across trials. Overall case verdict is '+c.verdict+'.','warn'));
    panel.append(...alerts(run));
    if(c.replay)panel.append(command(c.replay));
    const submenu=el('div','subtabs'),content=el('div','stack');
    panel.append(submenu,content);
    const choose=name=>{
      detail=name;
      for(const b of submenu.children)pressed(b,b.textContent===detail);
      content.replaceChildren(detail==='State diff'?stateDiff(run):detail==='Output'?output(run):trialTable(c));
    };
    for(const name of ['State diff','Output','Trials'])submenu.append(button('tab',()=>choose(name),name));
    choose(detail);
  }

  function stateDiff(run) {
    const box=el('div','stack'),rows=[],state=run.state;
    const checks=[...entries(run.jsonErrors).map(([k,v])=>k+' · '+v),...(state.violations||[])];
    for(const error of checks)box.append(note(error,'bad'));
    for(const error of state.errors||[])box.append(note(error,'warn'));
    for(const [name,kind] of entries(state.changes)) {
      rows.push([el('div','',name,el('div','bad',pretty(kind))),
        digest(own(base.state.files_sha256,name),kind==='created'?'Absent':'Unavailable'),
        digest(own(state.changed_sha256,name),kind==='deleted'?'Deleted':'Unavailable')]);
    }
    for(const [name,status] of entries(state.sqlite)){
      rows.push([name,own(base.state.sqlite,name)??'Unchecked',el('span',status==='ok'?'good':'bad',status)]);
    }
    const names=new Set([...Object.keys(base.json),...Object.keys(run.json),...Object.keys(run.jsonErrors)]);
    for(const name of names){
      const from=own(base.json,name),to=own(run.json,name);
      const change=from!==to?'Value changed':own(base.raw,name)!==own(run.raw,name)?'Bytes changed':'Same value';
      function cell(r,hash) {
        const text=own(r.jsonText,name);
        const d=digest(hash||own(r.raw,name));
        if(text===undefined)return d;
        const preview=el('code','preview',text||'(empty)');
        return el('div','',text.length>220?expand('View contents',preview):preview,d);
      }
      rows.push([el('div','',name,el('div','muted',to?change:'JSON unavailable')),cell(base,from),cell(run,to)]);
    }
    if(run.assertion)rows.push(['Assertion',base.assertion||'Unchecked',run.assertion]);
    if(rows.length)box.append(table(['File or check','Clean run','Fault trial'],rows));
    if(state.changed_files>entries(state.changes).length)
      box.append(note('Only the first 100 of '+state.changed_files+' file differences are shown.','warn'));
    const watched=Object.keys(base.state.files_sha256||{}).length;
    if (watched && !state.files_incomplete) box.append(el('p','muted','Watched files '+watched+' · Unexpected changes '+state.changed_files));
    if(!box.children.length)box.append(empty('No state checks recorded','Add --check-json, --check-file, --watch or --check-sqlite to check saved data.'));
    if(names.size||entries(state.changes).length)box.append(el('p','muted','Expand a digest to view the full SHA-256. Invalid JSON uses the raw file digest.'));
    return box;
  }
  function output(run) {
    const box=el('div','stack');
    if(run===base)box.append(stateDiff(run));
    for(const channel of ['stdout','stderr']){
      const changed=run[channel+'Changed'];
      box.append(el('h3','',channel,el('span',changed?' warn':' muted',changed?'  · changed':'  · same as baseline')));
      if(data.verbose){
        if(changed)box.append(expand('Clean run',el('pre','',base[channel]||'(empty)')));
        box.append(el('pre','',run[channel]||'(empty)'));
      }
    }
    if(!data.verbose)box.append(note('Captured text is omitted. Add --verbose when exporting to include stdout and stderr. Review logs before sharing.'));
    return box;
  }
  function trialTable(c){
    return table(['Trial','Outcome','Delivery','Time'],c.trials.map(t=>[
      button('btn',()=>{trialNo=t.number;detail='State diff';inspect();},'#'+t.number),
      el('span',t.verdict,pretty(t.verdict)),delivery[t.run.delivery],ms(t.run.duration)]));
  }
  function go(c,number){
    selected=c;trialNo=number;detail='State diff';filter='all';query='';
    show('experiments');$('detail').scrollIntoView({block:'nearest'});
  }
  function timeline(){
    const box=el('section','panel padded',el('h2','','Execution timeline'),
      el('p','muted','Measured process time in execution order. Copying, checkers and gaps between runs are excluded.'));
    const strip=el('div','timeline'), tracks=el('div','tracks');
    let elapsed=0;
    const longest=Math.max(1,...runs.map(r=>r.duration));
    function lane(label,run,cls,verdict,click) {
      const start=elapsed;elapsed+=run.duration;
      const title=label+' · '+ms(start)+' – '+ms(elapsed)+' · '+verdict;
      const part=el('span',cls); part.style.flex=String(run.duration);part.title=title;strip.append(part);
      const bar=el('i',cls);bar.style.width=100*run.duration/longest+'%';
      const row=click?button('trackrow',click):el('div','trackrow');
      row.title=title;
      row.append(el('div','label',label,el('div',cls,verdict)),el('div','track',bar),el('span','time',ms(run.duration)));
      if(click)row.append(icon('arrow','muted',14));
      else row.append(el('span','',icon('timeline','blue',14)));
      tracks.append(row);
      if(!click&&(!run.clean||data.verbose)) {
        const details=el('div','stack',...alerts(run));
        if(run!==base)details.append(stateDiff(run));
        details.append(output(run));tracks.append(expand('Inspect '+label.toLowerCase(),details));
      }
    }
    data.clean.forEach((r,i)=>lane(i<data.base?'Control':'Baseline '+(i+1-data.base),r,r.clean?'blue':'failed',r.clean?'Clean':'Invalid'));
    for(const c of cases)for(const t of c.trials)
      lane('#'+c.id+' '+pretty(c.fault.kind)+' · trial '+t.number,t.run,t.verdict,pretty(t.verdict)+' · '+delivery[t.run.delivery],()=>go(c,t.number));
    box.append(strip,el('div','row muted','0 ms',el('div','spacer'),ms(total)),
      el('div','row',el('h3','','Run durations'),el('div','spacer'),el('span','muted',runs.length+' processes')),tracks);
    $('view').append(box);
  }
  function historyView(){
    const box=el('section','panel padded',el('h2','','Verification history'),
      el('p','muted','Most recent checks first · up to 50 verifications of this test suite.'));
    if(!data.history.length)box.append(empty('No saved verification','Run fail-anything verify in the project, then regenerate this report.'));
    for(const record of [...data.history].reverse()){
      const s=record.summary,ok=s.exit_code===0&&record.baseline_matches;
      const label=ok?'Verified':s.exit_code===2?'Invalid baseline':s.failed?'Failed':'Inconclusive';
      const item=el('div','history',pill(ok?'handled':s.failed?'failed':'inconclusive',label),
        el('time','',date(record.started_ms)),el('span','muted',s.failed+' failed · '+s.handled+' handled · '+s.inconclusive+' inconclusive'));
      if (!record.baseline_matches)item.append(el('span','warn','Baseline mismatch'));
      box.append(item);
      const rows=cases.filter(c=>own(record.outcomes,c.id)).map(c=>[
        '#'+c.id+' '+pretty(c.fault.kind),el('span',c.verdict,pretty(c.verdict)),
        el('span',record.outcomes[c.id],pretty(record.outcomes[c.id]))]);
      if(rows.length)box.append(expand('Compare outcomes',table(['Case','This report','Verification'],rows)));
    }
    $('view').append(box);
  }
  show('experiments');
})();

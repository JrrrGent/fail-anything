// Optional offline browser regression. See docs/reporting.md for prerequisites.
'use strict';
const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const { join, resolve } = require('node:path');
const { pathToFileURL } = require('node:url');
const { chromium } = require('playwright-core');

async function run(browser, dir) {
  function cli(expected, ...args) {
    const p = spawnSync(resolve(process.argv[2]), args, {cwd: dir, encoding:'utf8'});
    assert.equal(p.status,expected,p.stderr || p.stdout);
  }
  fs.writeFileSync(join(dir,'input'),'1234');
  fs.writeFileSync(join(dir,'app.py'),String.raw`print('</script><script>window.injected=1</script>')
try:
    total=open('input').read()
except OSError:
    total='12'
try:
    open('out.json','w').write(total)
except OSError:
    pass`);
  cli(1,'test','--fault','missing,delay,partial-write','--check-json','out.json',
      '--capture-json','--repeat','2','--delay-ms','20','--','python','app.py');
  cli(1,'verify');
  cli(0,'report','--html','--verbose');
  const page = await browser.newPage({offline:true,viewport:{width:1360,height:910}});
  page.setDefaultTimeout(4000);
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => { if (m.type()==='error') errors.push(m.text()); });
  page.on('request', r => { if(!r.url().startsWith('file:')) errors.push(r.url()); });
  await page.addInitScript(() => Object.defineProperty(navigator,'clipboard',
    {value:{writeText:async text=>{window.copied=text;}}}));
  const html = pathToFileURL(join(dir,'.fail-anything','report.html')).href;
  await page.goto(html);
  const find = s => page.locator(s);
  const tab = name => find('button.tab').filter({hasText:name}).click();
  // Read, open-write and write each have their own delay site.
  assert.equal(await find('#list .case').count(),5);
  assert.equal(await find('.preview').first().textContent(),'1234');
  assert.equal(await find('.preview').last().textContent(),'12');
  await find('.command button').click();
  assert.equal(await page.evaluate(()=>window.copied),'fail-anything replay 001 --verbose');
  await tab('Output');
  assert.match(await find('pre').first().textContent(),/window.injected/);
  assert.equal(await page.evaluate(()=>window.injected),undefined);
  await tab('Trials');
  await find('#detail td button').last().click();
  assert.equal(await find('select').inputValue(),'2');
  await find('select').selectOption('1');
  await find('[aria-label="Toggle color theme"]').click();
  assert.equal(await find('html').getAttribute('class'),'light');
  await find('button.stat').filter({hasText:'Handled'}).click();
  assert.equal(await find('#list .case').count(),3);
  await find('input').fill('absent');
  assert.equal(await find('#list .case').count(),0);
  await find('button.stat').first().click();
  await find('input').fill('partial');
  assert.equal(await find('#list .case').count(),1);
  await tab('Timeline');
  assert.equal(await find('.trackrow').count(),13);
  await find('button.trackrow').last().click();
  assert.equal(await find('select').inputValue(),'2');
  await tab('Verification');
  assert.equal(await find('.history').count(),1);
  await find('summary').first().click();
  assert.equal(await find('tbody tr').count(),5);
  await page.setViewportSize({width:375,height:810});
  for (const name of ['Verification','Timeline','Experiments']) {
    await tab(name);
    assert(await page.evaluate(()=>document.documentElement.scrollWidth <= innerWidth),name);
  }
  assert.deepEqual(errors,[]);
  console.log('Offline report browser checks passed');
}

(async () => {
  const dir=fs.mkdtempSync(join(os.tmpdir(),'fail-anything-ui-'));
  const browser=await chromium.launch({channel:'chrome',headless:true});
  try { await run(browser,dir); }
  finally {await browser.close();fs.rmSync(dir,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});

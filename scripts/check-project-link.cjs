// Optional fixture for a real browser, the shipped JS bundle, and the Rust listener.
const {chromium}=require(process.env.VIBE_TEST_PLAYWRIGHT || 'playwright-core');
const assert=require('node:assert/strict');
const fs=require('node:fs');
(async()=>{
  const link=fs.readFileSync(0,'utf8').trim();
  const browser=await chromium.launch({headless:true});
  try {
    const context=await browser.newContext({viewport:{width:390,height:844}});
    await context.grantPermissions(['local-network-access'],{origin:'https://vibedaw.org'}).catch(()=>{});
    const page=await context.newPage();
    const errors=[];
    page.on('pageerror',e=>errors.push(e.name));
    const csp=[...fs.readFileSync("netlify.toml","utf8").matchAll(/Content-Security-Policy = "([^"]+)"/g)].at(-1)[1];
    await page.route('**/*',r=>{
      const url=new URL(r.request().url());
      if(url.hostname==='127.0.0.1')return r.continue();
      if(url.origin!=='https://vibedaw.org')return r.abort();
      if(url.pathname==='/mark.svg')return r.fulfill({path:'dist-portal/mark.svg'});
      if(url.pathname.endsWith('config.json'))return r.fulfill({json:{}});
      const asset=url.pathname.split('/').at(-1)||'index.html';
      if(!['connect.js','connect.css','index.html'].includes(asset))return r.abort();
      return r.fulfill({path:'dist-portal/connect/'+asset,headers:{'Content-Security-Policy':csp}});
    });
    await page.goto(link);
    await page.waitForSelector('#local',{timeout:7500});
    assert.equal(await page.evaluate(()=>location.hash),'');
    await page.evaluate(()=>new Promise((resolve,reject)=>{
      const db=indexedDB.open('keyval-store',1);
      db.onupgradeneeded=()=>db.result.createObjectStore('keyval');
      db.onerror=()=>reject(db.error);
      db.onsuccess=()=>{
        const tx=db.result.transaction('keyval','readwrite');
        const store=tx.objectStore('keyval');
        store.put([{id:'demo'},{id:'private'}],'vibe:projects');
        store.put({private:'different-account'},'vibe:projectOwners');
        for(const id of ['demo','private'])store.put({id,name:id,bpm:107,updatedAt:1000,tracks:[]},'vibe:project:'+id);
        tx.oncomplete=()=>{db.result.close();resolve()};
      };
    }));
    await page.click('#local');
    await page.getByRole('heading',{name:'Disconnected'}).waitFor({timeout:35000});
    assert.equal(errors.length,0);
  }finally{await browser.close();}
})().catch(e=>{console.error(e.name,'Browser recovery check failed');process.exitCode=1});

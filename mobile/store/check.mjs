// Checks App Store metadata against Apple's character limits.
import {readFileSync} from 'node:fs'
const limits={name:30,subtitle:30,promotional_text:170,description:4000,keywords:100,whats_new:4000,review_notes:4000}
for(const [field,limit] of Object.entries(limits)){
  const text=readFileSync(new URL(`en-US/${field}.txt`,import.meta.url),'utf8').replaceAll('\r\n','\n').trim()
  const count=[...text].length,ok=count>0&&count<=limit
  console.log(`${ok?'ok  ':'FAIL'} ${field}: ${count}/${limit}`)
  if(!ok)process.exitCode=1
}
for(const field of ['support_url','marketing_url','privacy_url']){
  const url=new URL(readFileSync(new URL(`en-US/${field}.txt`,import.meta.url),'utf8').trim())
  if(url.protocol!=='https:')throw new Error(`${field} must use https`)
  console.log(`ok   ${field}: ${url}`)
}

import { useEffect, useState } from "react";
import { api, Field, Notice, useRemote } from "../app-shared";
import { Toggle, Message } from "../network";
type Server={id:number;name:string;host:string;online:boolean;doh_capable:boolean;selected:boolean;active:boolean;synced:boolean;last_error:string;queued_batches:number};
type Deployment={version:number;managed:boolean;include_local:boolean;active_local:boolean;local_address:string;pending:boolean;phase:string;last_error:string;switching:boolean;cert_domain:string;cert_expires_at:string|null;has_certificate:boolean};
type Data={deployment:Deployment;servers:Server[]};
type Form={include_local:boolean;local_address:string;server_ids:number[]};
const edit=(v:Data):Form=>({include_local:v.deployment.include_local,local_address:v.deployment.local_address,server_ids:v.servers.filter(s=>s.selected).map(s=>s.id)});
const phases:Record<string,string>={draft:"未应用",ready:"已应用",queued:"等待配置",certificate:"正在配置证书",synchronizing:"等待服务器同步",checking:"正在检查 HTTPS",publishing:"正在更新 DNS",retry:"等待重试"};
export function DohDeployment({onChange}:{onChange:(remote:boolean,saved?:boolean)=>void}){
 const data=useRemote<Data>("/admin/doh/deployment");const [form,F]=useState<Form|null>(null);const [busy,B]=useState(false),[error,E]=useState(""),[message,M]=useState("");
 useEffect(()=>{if(data.data&&!form)F(edit(data.data))},[data.data,form]);
 useEffect(()=>{if(data.data)onChange(data.data.deployment.managed,true)},[data.data?.deployment.managed,data.data?.deployment.phase,data.data?.deployment.pending]);
 useEffect(()=>{const t=window.setInterval(()=>data.refresh(),5000);return()=>window.clearInterval(t)},[]);
 async function run(retry=false){if(!form||!data.data)return;B(true);E("");M("");try{
 const next=await api<Data>(retry?"/admin/doh/deployment/switch":"/admin/doh/deployment",retry?"POST":"PUT",retry?{version:data.data.deployment.version}:{...form,version:data.data.deployment.version});
 F(edit(next));data.refresh();onChange(true,true);window.dispatchEvent(new Event("astriva:doh-settings"));M("已安排自动配置，可在此查看各服务器状态。");
 }catch(e){E((e as Error).message)}finally{B(false)}}
 const d=data.data?.deployment;
 return <section className="card settings-card doh-provider-card"><h2>解析服务器</h2><Notice text={error||data.error}/><Message text={message} good/>
 {d&&form&&<>
 <p>配置状态：<span className={"badge "+(d.phase==="ready"?"good":"neutral")}>{phases[d.phase]||d.phase}</span></p>
 <Notice text={d.last_error}/>
 <p className="muted">远端证书自动申请及续签。仅为选中的解析位置发布 DNS 记录，所有记录遵循 Cloudflare 代理开关。</p>
 {d.cert_expires_at&&<p className="muted">证书到期：{new Date(d.cert_expires_at).toLocaleDateString("zh-CN",{timeZone:"Asia/Hong_Kong"})}</p>}
 <form onSubmit={e=>{e.preventDefault();run()}}><fieldset className="doh-target-list doh-target-controls" disabled={busy||d.switching}>
 <div className="doh-target-choice doh-target-local"><Toggle label="面板本机" on={form.include_local} set={v=>F({...form,include_local:v})}/>
 {d.managed&&d.active_local&&<span className="badge good">当前解析入口</span>}
 {form.include_local&&<Field label="本机公网 IP"><input value={form.local_address} required onChange={e=>F({...form,local_address:e.target.value})} placeholder="IPv4 或 IPv6"/></Field>}
 </div>
 <div className="doh-target-grid" role="group" aria-label="远端解析服务器">
 {data.data?.servers.map(v=><div className="doh-target-choice" data-selected={form.server_ids.includes(v.id)} key={v.id}>
 <fieldset disabled={!v.doh_capable&&!form.server_ids.includes(v.id)} className="doh-target-list"><Toggle label={v.name} hint={v.host||"等待公网 IP"} on={form.server_ids.includes(v.id)} set={on=>F({...form,server_ids:on?[...form.server_ids,v.id]:form.server_ids.filter(id=>id!==v.id)})}/></fieldset>
 <div className="row-actions"><span className={"badge "+(v.online?"good":"bad")}>{v.online?"在线":"离线"}</span>{!v.doh_capable&&<span className="badge neutral">需更新 Agent</span>}{v.active&&<span className="badge good">当前解析入口</span>}{v.selected&&<span className="badge neutral">{v.synced?"已同步":"等待同步"}</span>}</div>
 {(v.selected||v.active)&&<>{v.last_error&&<details className="doh-target-error"><summary>异常详情</summary><Notice text={v.last_error}/></details>}<p className="muted">待回传日志 {v.queued_batches} 批</p></>}
 </div>)}
 </div>
 <div className="row-actions doh-target-actions"><button className="primary" disabled={!form.include_local&&!form.server_ids.length}>{busy?"保存中…":"保存并自动配置"}</button>
 {d.managed&&<button type="button" className="secondary" onClick={()=>run(true)}>重新检查并应用</button>}
 <button type="button" className="secondary" onClick={()=>data.refresh()}>刷新状态</button></div>
 </fieldset></form>
 </>}
 </section>
}

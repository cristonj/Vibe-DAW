import React,{useEffect,useRef,useState} from 'react'
import {ActivityIndicator,Text,View} from 'react-native'
import {Button,s} from '../ui'
import ScorePicker from './ScorePicker'
import ScoreView from './ScoreView'
import type {ScoreCall,ScoreResult} from './types'
export default function ScoreScreen({songId,call,dark=true}:{songId:string,call:ScoreCall,dark?:boolean}){
 const [selected,select]=useState<number[]|null>(null),[score,set]=useState<ScoreResult>(),[busy,wait]=useState(true),[error,fail]=useState(''),[retry,refresh]=useState(0)
 // An inline call prop must not trigger another request on every render.
 const request=useRef(call)
 useEffect(()=>{request.current=call})
 useEffect(()=>{set(undefined);select(null)},[songId])
 useEffect(()=>{
  let active=true
  wait(true);fail('')
  request.current({type:'score',id:songId,tracks:selected}).then(r=>{if(active)set(r)}).catch(e=>{if(active)fail(e instanceof Error?e.message:String(e))}).finally(()=>{if(active)wait(false)})
  return ()=>{active=false}
 },[songId,selected,retry])
 return <View style={s.fill}>
 {!!score&&<ScorePicker tracks={score.tracks} shown={score.shown} selected={selected} onChange={select}/>}
 {error?<View style={s.page}><Text style={s.error}>{error}</Text><Button label="Retry" on={()=>{select(null);refresh(retry+1)}}/></View>
 :score?<View style={[s.fill,busy&&{opacity:.5}]}><ScoreView musicxml={score.musicxml} dark={dark}/></View>
 :<ActivityIndicator style={s.fill}/>}
 </View>
}

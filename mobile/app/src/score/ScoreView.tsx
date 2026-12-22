import React,{useEffect,useRef,useState} from 'react'
import {ActivityIndicator,StyleSheet,Text,View} from 'react-native'
import {WebView,type WebViewMessageEvent} from 'react-native-webview'
import html from './osmdHtml'
const source={html}
type Props={
 musicxml:string
 dark?:boolean
 /** Reserved for a playback cursor. It has no effect yet. */
 currentSeconds?:number
}
export default function ScoreView({musicxml,dark=false}:Props){
 const web=useRef<WebView<object>>(null)
 const [ready,setReady]=useState(false),[busy,wait]=useState(true),[error,fail]=useState('')
 useEffect(()=>{
  if(!ready)return
  wait(true);fail('')
  web.current?.injectJavaScript(`window.showScore(${JSON.stringify(musicxml)},${dark});true;`)
 },[ready,musicxml,dark])
 function receive(e:WebViewMessageEvent){
  const message=JSON.parse(e.nativeEvent.data) as {type:'ready'|'rendered'|'error',message?:string}
  if(message.type==='ready')return setReady(true)
  wait(false)
  if(message.type==='error')fail(message.message||'Unknown error')
 }
 // The system can end a WebView process in the background. Load the page again.
 function restart(){setReady(false);web.current?.reload()}
 const background=dark?'#09090a':'#fff'
 return <View style={{flex:1,backgroundColor:background}}>
 <WebView<object> ref={web} source={source} originWhitelist={['about:blank']} onMessage={receive} onContentProcessDidTerminate={restart} style={{flex:1,backgroundColor:background}} scalesPageToFit setBuiltInZoomControls setDisplayZoomControls={false} setSupportMultipleWindows={false} allowsLinkPreview={false}/>
 {busy&&<View pointerEvents="none" style={[StyleSheet.absoluteFill,styles.center]}><ActivityIndicator color="#777"/></View>}
 {!!error&&<View style={[StyleSheet.absoluteFill,styles.center,{backgroundColor:background}]}><Text style={{color:dark?'#f3f3f3':'#222',fontSize:16,textAlign:'center'}}>Could not draw this score. {error}</Text></View>}
 </View>
}
const styles=StyleSheet.create({center:{alignItems:'center',justifyContent:'center',padding:24}})

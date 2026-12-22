// Runs inside the WebView. The app calls showScore(xml, dark); the page answers
// with ready, rendered or error messages.
(function(){
 var post=function(message){if(window.ReactNativeWebView)window.ReactNativeWebView.postMessage(JSON.stringify(message))}
 var view=null,latest=0
 window.showScore=function(xml,dark){
  var job=++latest
  document.body.classList.toggle('dark',!!dark)
  Promise.resolve().then(function(){
   if(!view){
    view=new opensheetmusicdisplay.OpenSheetMusicDisplay('score',{backend:'svg',autoResize:true,drawTitle:false,drawComposer:false,drawPartNames:true,drawPartAbbreviations:false,autoBeam:true,drawingParameters:'compacttight'})
    // Room for section markers above the first staff, and names to tell parts apart.
    view.EngravingRules.PageTopMarginNarrow=4
    view.zoom=.75
   }
   return view.load(xml)
  }).then(function(){
   // A newer selection replaced this one while it loaded.
   if(job!==latest)return
   view.render()
   window.scrollTo(0,0)
   post({type:'rendered'})
  }).catch(function(e){if(job===latest)post({type:'error',message:String(e&&e.message||e)})})
 }
 post({type:'ready'})
})()

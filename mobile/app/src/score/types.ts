// Vibe listens to audio tracks on the computer and only when one is chosen.
export type ScoreTrack={index:number,name:string,audio?:boolean}
export type ScoreRequest={type:'score',id:string,tracks:number[]|null}
export type ScoreResult={revision:string,musicxml:string,tracks:ScoreTrack[],shown?:number[]}
export type ScoreCall=(request:ScoreRequest)=>Promise<ScoreResult>

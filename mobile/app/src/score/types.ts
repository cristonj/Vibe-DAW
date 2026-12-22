export type ScoreTrack={index:number,name:string}
export type ScoreRequest={type:'score',id:string,tracks:number[]|null}
export type ScoreResult={revision:string,musicxml:string,tracks:ScoreTrack[]}
export type ScoreCall=(request:ScoreRequest)=>Promise<ScoreResult>

// What VoiceOver reads for controls that only draw a shape.
export const stepLabel = (instrument: string, step: number, on: boolean) =>
  instrument + ", step " + (step + 1) + ", " + (on ? "on" : "off");
export const noteLabel = (pitch: string, place: string, beats: number) =>
  pitch +
  ", bar " +
  place +
  ", " +
  Number(beats.toFixed(2)) +
  (beats === 1 ? " beat" : " beats");
export const trackLabel = (name: string, clips: number) =>
  "Select " + name + ", " + clips + (clips === 1 ? " clip" : " clips");
export const clipLabel = (
  clip: string,
  track: string,
  first: number,
  last: number,
) =>
  [clip, track, first === last ? "bar " + first : `bars ${first} to ${last}`]
    .filter(Boolean)
    .join(", ");
export const clockLabel = (seconds: number) => {
  const whole = Math.max(0, Math.floor(seconds)),
    minutes = Math.floor(whole / 60);
  return (minutes ? minutes + " min " : "") + (whole % 60) + " sec";
};

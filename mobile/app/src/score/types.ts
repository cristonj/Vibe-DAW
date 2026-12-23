// Vibe listens to audio tracks on the computer and only when one is chosen.
export type ScoreTrack = { index: number; name: string; audio?: boolean };
export type ScoreRequest = {
  type: "score";
  id: string;
  tracks: number[] | null;
  chords?: boolean;
  reading?: ReadingRequest;
};
export type ScoreResult = {
  revision: string;
  reading?: Reading;
  musicxml: string;
  tracks: ScoreTrack[];
  shown?: number[];
  chords?: Chord[];
};
export type ScoreCall = (request: ScoreRequest) => Promise<ScoreResult>;

export type Chord = {
  bar: number;
  name: string;
  shape?: {
    base: number;
    rows: number;
    open: number[];
    strings: ([number, number] | null)[];
    barre?: [number, number, number] | null;
  };
};

type Override = {
  index: number;
  instrument?: string;
  clef?: string;
  shift?: number;
  view?: string;
  tuning?: string;
};
export type ReadingRequest = {
  first?: number;
  last?: number;
  grid?: number;
  thirds?: boolean;
  concert?: boolean;
  names?: boolean;
  fingers?: boolean;
  markers?: boolean;
  muted?: boolean;
  parts?: Override[];
};
export type Reading = Required<Omit<ReadingRequest, "parts">> & {
  parts: (Required<Omit<Override, "tuning">> & { tuning: string | null })[];
  grids: number[];
  clefs: string[];
  views: string[];
  instruments: {
    name: string;
    clef: string;
    shift: number;
    tunings: string[];
  }[];
  end: number;
  starts: number[];
};
export type ViewerProps = {
  musicxml: string;
  dark?: boolean;
  zoom?: number;
  index?: number;
  follow?: boolean;
  onBar?: (index: number) => void;
};

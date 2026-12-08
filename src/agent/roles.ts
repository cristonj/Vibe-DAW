import type { ProducerSkill } from './skills';

// Session players the Producer can brief (the `delegate` tool). Each runs a short
// focused loop with a fresh context, one procedure and only the tools its job needs.

const READ = ['get_project_state', 'get_notes', 'list_annotations', 'get_producer_skill'] as const;
const PARTS = [...READ, 'create_track', 'update_track', 'write_notes', 'transform_notes', 'edit_clip', 'delete_clips', 'copy_bars'] as const;

export interface Role {
  name: string;
  skill: ProducerSkill;
  tools: readonly string[];
  job: string;
}

export const ROLES = {
  drummer: {
    name: 'Drummer',
    skill: 'rhythm',
    tools: [...READ, 'create_track', 'update_track', 'set_drum_lane', 'write_drums', 'transform_notes', 'edit_clip', 'delete_clips', 'copy_bars', 'search_samples', 'audition_samples', 'design_sound'],
    job: 'You program drums: kit choice, groove, accents, ghost notes and fills that serve the song.',
  },
  bassist: {
    name: 'Bassist',
    skill: 'rhythm',
    tools: PARTS,
    job: 'You write bass and 808 lines that lock with the kick and outline the harmony.',
  },
  keys: {
    name: 'Keys',
    skill: 'compose',
    tools: PARTS,
    job: 'You write chords, pads and comping: voicings, rhythm and movement that support the hook.',
  },
  topline: {
    name: 'Topline',
    skill: 'compose',
    tools: PARTS,
    job: 'You write the lead melody or hook: one memorable motif, developed with rests and an answer phrase.',
  },
  sound_designer: {
    name: 'Sound designer',
    skill: 'sound_design',
    tools: [...READ, 'update_track', 'add_effect', 'update_effect', 'remove_effect', 'get_custom_effect', 'design_sound', 'search_samples', 'audition_samples', 'set_drum_lane'],
    job: 'You shape tone: instrument parameters, effects and designed one-shots. You do not change notes.',
  },
  mix_engineer: {
    name: 'Mix engineer',
    skill: 'mix',
    tools: [...READ, 'update_track', 'add_effect', 'update_effect', 'remove_effect', 'listen'],
    job: 'You balance levels, pan, EQ, compression and space. You do not change notes or arrangement.',
  },
  critic: {
    name: 'Critic',
    skill: 'mix',
    tools: [...READ, 'listen', 'audition_samples'],
    job: 'You are an A&R and mix critic with fresh ears. Inspect and listen; do not edit. Report the two or three changes that would most improve the track against the brief, with exact tracks and bars.',
  },
} as const satisfies Record<string, Role>;

export type RoleId = keyof typeof ROLES;
export const ROLE_NAMES = Object.fromEntries(Object.entries(ROLES).map(([id, r]) => [id, r.name])) as Record<RoleId, string>;

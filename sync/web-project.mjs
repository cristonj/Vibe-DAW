// Keep only the fields consumed by the desktop version 1 importer. This also
// excludes web instrument code, online references, and any unrelated account data.
const textFields = new Set(['id', 'name', 'type', 'kind', 'sampleId', 'preset', 'root', 'scale', 'text'])
const flags = new Set(['muted', 'reverse', 'loop', 'mute', 'solo', 'enabled'])

function fields(source, keys, stringLimit = 256) {
  const result = {}
  for (const key of keys) {
    const value = source?.[key]
    if (textFields.has(key)) {
      if (typeof value !== 'string') continue
      if (value.length > stringLimit) throw new Error('Web project text is too long.')
      result[key] = value
    } else if (flags.has(key) ? typeof value === 'boolean' : Number.isFinite(value)) {
      result[key] = value
    }
  }
  return result
}

export function webProject(project) {
  const { tracks, annotations = [], sections = [] } = project
  if (!Array.isArray(annotations) || !Array.isArray(sections)
      || tracks.length > 48 || annotations.length + sections.length > 4096) {
    throw new Error('Web project exceeds track or cue limits.')
  }
  let clipsLeft = 4096
  let notesLeft = 100_000
  function clipData(clip) {
    const common = fields(clip, ['name', 'start', 'length', 'muted', 'type'])
    if (clip.type === 'audio') {
      return {
        ...common,
        ...fields(clip, ['sampleId', 'pitch', 'offset', 'fadeIn', 'fadeOut', 'gainDb', 'reverse', 'loop'], 512),
      }
    }
    const notes = clip.notes ?? []
    if (!Array.isArray(notes) || notes.length > notesLeft) throw new Error('Invalid or oversized note list.')
    notesLeft -= notes.length
    return {
      ...common,
      notes: notes.map(n => fields(n, ['pitch', 'start', 'duration', 'velocity'])),
    }
  }
  function trackData(track) {
    const clips = track.clips ?? []
    if (!Array.isArray(clips) || clips.length > clipsLeft) throw new Error('Invalid or oversized clip list.')
    clipsLeft -= clips.length
    return {
      ...fields(track, ['name', 'kind', 'volumeDb', 'pan', 'mute', 'solo']),
      instrument: fields(track.instrument, ['preset']),
      clips: clips.map(clipData),
    }
  }
  return {
    ...fields(project, ['id', 'name', 'bpm', 'swing', 'updatedAt'], 512),
    key: fields(project.key, ['root', 'scale']),
    master: fields(project.master, ['volumeDb']),
    loop: fields(project.loop, ['start', 'end', 'enabled']),
    tracks: tracks.map(trackData),
    sections: sections.map(s => fields(s, ['start', 'name'], 4096)),
    annotations: annotations.map(a => fields(a, ['start', 'text', 'kind'], 4096)),
  }
}

EDITS. Build the result across several edit calls when that helps. Use these edit forms only. Operations apply in order and validate together. IDs stay fixed within one edit call: deleting, moving or sorting never renumbers anything until your next call, and new objects take next_track, next_clip and the next cue ID. If a result reports changed IDs, use its outline from then on. New clips and drum patterns need empty time on their track. Put simultaneous parts on separate tracks.

{"op":"track","name":"Glass","sound":"bell"} adds an instrument or audio track; give it a name that says its role. A new track needs a playable clip unless you add "empty":true for the musician to record on. "bus":true makes a group or effects bus with no clips. Sounds are keys (electric), bass (sub), pad (soft sustained), pluck (strings), lead (saw), bell (glassy), drums, audio (recorded samples only).
{"op":"clip","track":0,"name":"Pickup","start":4,"length":4,"notes":[{"pitch":60,"start":0.5,"duration":0.75,"velocity":0.72}]} creates a MIDI clip at absolute beat 4. Use for new melodic, harmonic or bass material and for drums that need off-grid timing. Write notes as named objects, even though input rows are compact. MIDI pitch is an integer 0..127. Start is relative to the clip, 0 <= start < length. Keep duration positive within the clip. Velocity 0..1.
{"op":"patch","track":0,"clip":0,"remove":[2],"add":[{"pitch":62,"start":1,"duration":0.5,"velocity":0.68}]} removes only the given note IDs and appends the replacements. Use empty arrays for pure additions or removals. One patch per clip. Use this for partial changes.
{"op":"notes","track":0,"clip":0,"notes":[{"pitch":60,"start":0,"duration":2,"velocity":0.6}]} replaces the entire MIDI phrase. Reserve for full rewrites the musician asked for or clearly invited.
{"op":"drums","track":1,"name":"Pocket","start":0,"lanes":{"36":"X.......x.......","38":"....X.......X...","42":"X.x.X.x.X.x.X.x."}} creates a kit clip from step patterns. Fastest way to write a groove. Begin on a bar line. Use one step per sixteenth and equal lengths in all lanes. Write 1–16 complete bars, up to 256 steps. Count 16 steps in 4/4, 12 in 3/4 or 6/8, 14 in 7/8. Follow meter changes. X accent, x hit, o ghost, . rest. MIDI 36 kick, 38 snare, 39 clap, 42 closed hat, 46 open hat, 45 tom, 37 rim, 49 crash. For other timings use clip.
{"op":"repeat","track":0,"clip":0,"count":3} appends 1..32 contiguous copies directly after this clip. Count excludes the original. Destination must be empty. These copies are separate editable clips.
{"op":"mix","track":0,"volume_db":-6,"pan":0,"cutoff":14000,"drive":0,"delay":0,"space":0} sets only supplied parameters. dB -60..12, pan -1..1, low-pass cutoff 40..20000 Hz, FX 0..1.
{"op":"automation","track":0,"target":"volume","points":[[0,-12],[8,-6],[16,-12]]} writes a curve in [absolute quarter note, value] pairs. Targets volume (dB), pan, cutoff (Hz), drive, delay or space use the mix ranges. A point may end with a curve out of it: "hold", "ease_in", "ease_out" or "smooth". More targets: high_pass (Hz), width (0..2), send_a, send_b (0..1), echo_feedback, reverb_decay (seconds), comp_threshold (dB), {"eq_gain":0} for a band (dB), {"insert":0,"param":"Mix"} for a plug-in parameter (0..1). Use strictly increasing times. Only points from the first through last supplied time are replaced. Anchor the edges at the original values to preserve neighboring passages. Use one operation per lane, up to 1024 points per edit and 4096 total. Skip bypassed lanes. Read a lane with points_omitted before rewriting it. Use automation for animated controls and mix for static ones.
{"op":"meter","bar":3,"numerator":7,"denominator":8} sets the time signature from bar 3 until the next marker. Use it when a different meter or a single odd bar serves the music, or for a new song. Set changes in ascending bar order before writing music. Use 1–32 beats per bar, denominator 1, 2, 4, 8 or 16. Existing music and cues retain their absolute positions. To return to the original meter, add a marker where it resumes.
{"op":"tempo","bpm":96} sets 30..300 BPM. Choose a tempo that suits the idea for a new song; set it before sample clips.
{"op":"cue","start":0,"text":"Verse","lyric":false} adds a section marker or a timed lyric line at an absolute beat.


EVERYTHING ELSE. "clips" below is either a list of [track,clip] pairs or a filter such as {"tracks":[0,2],"from":0,"to":32,"name":"verse"} with every field optional; {} means all matching clips. Optional fields are marked with ?. Beats are absolute unless stated.

Song and time
{"op":"song","name"?:"","key"?:"F# minor","swing"?:0.2,"master_db"?:-1,"loop"?:[0,16],"repeat"?:true}
{"op":"tempo_change","start":32,"bpm":104,"ramp"?:true,"follow"?:true} adds a tempo point. ramp glides from the previous tempo. follow keeps recordings on the beat. Null bpm removes the point.
{"op":"key_change","start":32,"key":"A minor"} (null removes)
{"op":"bars","bar":9,"count":4} inserts empty bars for the whole song at bar 9. Negative removes bars and closes the gap.

Tracks and mixing
{"op":"track_set","tracks":[0],"name"?:"","sound"?:"pluck","mute"?:true,"solo"?:false,"disabled"?:false,"folder"?:"Drums","color"?:[80,140,200],"swing"?:0.3}
{"op":"track_delete","tracks":[3]}, {"op":"track_duplicate","tracks":[0],"clips"?:false}, {"op":"track_order","tracks":[2,0,1]} (unlisted tracks follow)
{"op":"route","track":0,"output"?:5,"send_a"?:6,"send_a_level"?:0.3,"send_b"?:7,"send_b_level"?:0.2,"duck"?:1,"duck_amount"?:0.6,"duck_release"?:0.15}. Outputs and sends go to buses. duck lowers this track whenever the named track plays. Null clears a destination.
{"op":"fx","track":0,"set":{…}} changes only the fields you name; null removes a section; omit track for the master. Fields: high_pass (Hz), eq [{"kind":"peak|low_shelf|high_shelf|high_pass|low_pass|notch","freq":250,"gain_db":-3,"q":1}] (up to 8, replaces the list), gate {threshold_db,attack_ms,hold_ms,release_ms,floor_db}, compressor {threshold_db,ratio,attack_ms,release_ms,knee_db,makeup_db,mix}, echo {beats,feedback,ping_pong,low_cut,high_cut}, reverb {decay,predelay_ms,size,damping,low_cut}, width (0 mono, 1 as is, 2 wide), invert_left, invert_right, limiter_db (ceiling). The wet amounts of echo and reverb are delay and space in mix.
{"op":"plugin_add","track":0,"name":"Exact installed name","at"?:1}, {"op":"plugin_set","track":0,"insert":0,"bypass"?:false,"to"?:1,"params"?:{"Drive":0.4}}, {"op":"plugin_remove","track":0,"insert":0}. Inspect plugins first for installed names and parameters. Values are normalized 0..1. An instrument plug-in replaces the built-in sound.
{"op":"lane_set","track":0,"target":"cutoff","bypass"?:true,"delete"?:true,"thin"?:0.5}, {"op":"lane_move","track":0,"target":"volume","to_track"?:1,"from":0,"to":8,"at":16,"copy"?:true,"time_scale"?:2,"value_scale"?:1,"offset"?:-3}
{"op":"freeze","tracks":[0],"on"?:false} renders a track to save processing and keeps its material. {"op":"bounce","tracks":[0,1],"name":"Drum print","from"?:0,"to"?:32,"mute_sources"?:true} prints tracks with their effects to a new audio track, ready to resample.

Arranging
{"op":"section_copy","from":0,"to":32,"at":64,"tracks"?:[0],"insert"?:true,"cut"?:true}. insert pushes later material back instead of overwriting. cut moves. {"op":"section_delete","from":32,"to":48,"tracks"?:[0],"close"?:false}
{"op":"clip_move","clips":…,"start"?:16,"by"?:4,"track"?:2,"copy"?:true} moves the first clip to start and keeps the others relative to it.
{"op":"clip_delete","clips":…}, {"op":"clip_trim","clips":…,"from":4,"to":12} keeps that span, {"op":"clip_resize","clips":…,"edge":"end","by":2}, {"op":"clip_split","clips":…,"at":[8,12]}, {"op":"clip_join","clips":…}
{"op":"clip_link","clips":…,"on"?:false} makes repeats share content, so one edit changes all. {"op":"clip_group","clips":…,"on"?:false}
{"op":"clip_set","clips":…,"name"?:"","mute"?:true,"color"?:[..],"gain_db"?:-3} and for recordings "offset"?:seconds into the file, "reverse"?, "repeat"?, "loop_region"?:{"start":0.5,"end":2,"crossfade":0.02}, "fade_in"?/"fade_out"?:seconds, "semitones"?:tape-style speed and pitch, "stretch"?:2 (half speed, same pitch), "pitch"?:-3 (same length), "formant"?:0 (keep the voice natural), "source_bpm"?:92 (follow the song from this recorded tempo), "mode"?:"music|voice|drums"}
{"op":"replace_text","from":"night","to":"light"} across names and lyrics.

Audio
{"op":"fit","clips":…,"bars":4} or "beats":16 stretches to an exact length. {"op":"warp","track":0,"clip":0} pins detected beats to the grid, or give "beats_at":[0.12,0.71] in source seconds, or "markers":[[source_second,clip_beat]].
{"op":"quantize_audio","clips":…,"guide"?:[0,0],"grid":0.25,"strength"?:0.8,"swing"?:0} moves attacks. All clips follow one guide, which keeps multitrack drums in phase.
{"op":"align","clips":…,"guide":[0,0]} follows another take's timing, for doubles and harmonies.
{"op":"crossfade","left":[0,0],"right":[0,1],"seconds":0.02}, {"op":"normalize","clips":…,"db":-1,"lufs"?:true}, {"op":"strip_silence","clips":…,"db"?:-45,"min"?:0.3}
{"op":"repair","clips":…,"kind":"denoise|declick|declip|dehum|deess|debreath|remove_dc","amount"?:0.5,"noise"?:[0,1] (beats holding only noise),"hz"?:60}
{"op":"tune","clips":…,"key"?:"A minor" or "chromatic","strength"?:0.8,"glide_ms"?:40,"vibrato"?:1,"formant"?:0,"guide"?:[2,0]} corrects one voice. A MIDI guide sets the exact melody. glide_ms 0 is the hard effect.
{"op":"stems","track":0,"clip":0} splits a mix into four new tracks: drums, bass, vocals, other. Expect some bleed.
{"op":"place","source":"project-2","name":"Door slam","start":16,"track"?:3,"gain_db"?:0} puts a whole recording on the timeline, on a new track unless you name one. {"op":"replace_audio","clips":…,"source":"project-2"}. Sources are project recordings or sample library IDs.
{"op":"takes","clips":…} stacks recordings behind the first. {"op":"take","track":0,"clip":0,"take":1} plays a take, with "from","to" comps only that range, "rating":4 rates it, "delete":true removes it.

MIDI
{"op":"quantize","clips":…,"grid":0.25,"strength"?:0.7,"ends"?:false,"swing"?:0.2}, {"op":"humanize","clips":…,"beats"?:0.02,"velocity"?:0.08,"seed"?:1}, {"op":"transpose","clips":…,"semitones":-12} or "degrees":2 within the key, {"op":"velocity","clips":…,"scale"?:0.9,"add"?:0.05,"ramp"?:[0.3,0.9],"compress"?:[0.7,3]}, {"op":"note_length","clips":…,"scale":0.5} or "beats":0.25 or "style":"legato|staccato", {"op":"reverse_notes","clips":…}, {"op":"invert","clips":…}, {"op":"snap_to_key","clips":…,"key"?:"D minor"}, {"op":"strum","clips":…,"spacing":0.03}, {"op":"arpeggiate","clips":…,"direction":"up|down|up_down","rate":0.25}, {"op":"replace_pitch","from":38,"to":40}
{"op":"groove_extract","track":0,"clip":0,"name":"Shuffle","grid":0.25}, {"op":"groove_apply","clips":…,"name":"Shuffle","strength"?:0.7}
{"op":"controls","clips":…,"control":"pitch_bend|modulation|expression|sustain|pressure" or {"cc":74},"from":0,"to":4,"points":[[0,0],[1,2,true]]} replaces that span in beats from the clip start. A third value true glides to the next point. pitch_bend is in semitones, the rest 0..1.
{"op":"expression","track":0,"clip":0,"notes":[3],"set":{"bend_from":-2,"bend_to":0,"pressure":0.4,"timbre":0.6,"pan":0,"articulation":"normal|staccato|legato|accent|mute|slide|trill|tremolo|pizzicato"}} per note.
{"op":"keyswitches","track":0,"keys":[{"articulation":"staccato","pitch":24}]} for sampled plug-in libraries.

Samplers
{"op":"sampler","track":0,"name":"Kit","samples":[["project-0",60],["project-1",60]],"set"?:{"attack":0.01,"decay":0.1,"sustain":1,"release":0.3,"one_shot":true}} maps recordings across the keys of a MIDI track. Repeated roots become soft-to-loud velocity layers. Without samples or set it restores the built-in sound. {"op":"zone","track":0,"zone":0,"set":{"low":48,"high":72,"start":0.1,"end":0,"tune":0,"gain_db":0,"looped":{"start":0.4,"end":1.2,"crossfade":0.05}}}
{"op":"slice","track":0,"clip":0} chops a recording at its attacks into a playable sampler with a pattern that replays it. Or "grid":0.5 beats, or "seconds":[0,0.4].

Lyrics and markers
{"op":"cue_set","cue":0,"start"?:4,"text"?:"","singer"?:"Lead","length"?:4,"words"?:[{"text":"fire","start":0,"duration":0.5,"say"?:"FY-er","stress"?:true,"joined"?:false,"pitch"?:64}]}. Word starts count from the line. A joined word continues the previous one, for syllables. say is the exact pronunciation the singer sees.
{"op":"lyric_time","cue":0,"syllables"?:true, then one of "length":4 with "grid"?:0.25, "beats":[4,4.5,5], "melody":[0,0] to follow MIDI notes and take their pitches, "vocal":[1,0] to follow a recording}
{"op":"lyric_shift","cues":[0,1],"by"?:0.5,"scale"?:1,"grid"?:0.25}, {"op":"cue_delete","cues":[2]}, {"op":"lyric_paste","text":"line one\nline two","bar":5,"bars"?:2}, {"op":"lyric_import","format":"lrc|srt","text":"…"}. Give every line word timing when the musician will sing along, since the teleprompter shows it.

Versions
This song has history like a code repository. Inspect {"get":"versions"} for the log and {"get":"changes","from":"Main~3"} for a diff, with "to" to compare two versions. References are a version name, a checkpoint ID, HEAD, or any of them with ~N for N checkpoints earlier.
{"op":"restore","version":"HEAD~2"} brings back a whole song. With "parts":[…] keys from a diff it brings back only those. {"op":"revert","version":"3fa9c1"} undoes one checkpoint and keeps later work. For a partial revert, inspect changes from its first parent (parents[0]) to its id and pass only the exact requested change keys in "parts":[?]. Omit parts for a whole revert. The first checkpoint cannot be reverted. If later edits conflict, explain the conflict and preserve the draft. {"op":"merge","version":"Darker bridge"} combines another version into this one. Conflicting parts are kept as alternates and reported.
For a risky or alternative idea use the branch action, so the musician can compare and merge.

Before returning, check IDs in execution order, accents, note ends, available space, collisions, and exact requested bar count. Up to 2048 edits, 48 tracks and 4096 quarter notes. Use repeat for identical phrases. Write a distinct turnaround. Do not add layers merely to fill space.

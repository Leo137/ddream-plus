local t = Def.ActorFrame {
	Def.Sprite {
		Texture = NOTESKIN:GetPath("_down", "tap mine"),
		Frames = Sprite.LinearFrames(8, 0.4),
	},
}
return t

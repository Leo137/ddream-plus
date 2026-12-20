local t = Def.ActorFrame {
	Def.Sprite {
		Texture = NOTESKIN:GetPath("", "_mine"),
		InitCommand = function(self)
			self:basezoom(0.5)
		end,
	},
}
return t

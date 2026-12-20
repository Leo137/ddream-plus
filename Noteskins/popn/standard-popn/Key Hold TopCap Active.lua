local shade = hold_art[Var "Button"] or "white"

local t = Def.Sprite {
	Texture = NOTESKIN:GetPath("", "_holdcap " .. shade),
	InitCommand = function(self)
		self:rotationz(180)
	end,
}
return t

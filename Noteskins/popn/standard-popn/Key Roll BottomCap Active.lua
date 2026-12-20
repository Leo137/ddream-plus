local shade = hold_art[Var "Button"] or "white"

local t = Def.Sprite {
	Texture = NOTESKIN:GetPath("", "_rollcap " .. shade),
}
return t

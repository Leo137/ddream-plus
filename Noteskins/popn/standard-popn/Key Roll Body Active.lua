local shade = hold_art[Var "Button"] or "white"

local t = Def.Sprite {
	Texture = NOTESKIN:GetPath("", "_rollbody " .. shade),
}
return t

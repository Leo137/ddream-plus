local shade = hold_art[Var "Button"] or "white"

-- Hold drawing uses the texture's unzoomed size, so the body art is tagged
-- down to 32px to match pop'n column spacing. Etterna ignores sprite
-- diffuse on hold parts, so the texture already carries the lane tint.
local t = Def.Sprite {
	Texture = NOTESKIN:GetPath("", "_holdbody " .. shade),
}
return t

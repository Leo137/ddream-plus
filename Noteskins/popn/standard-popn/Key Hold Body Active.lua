local button = Var "Button"
local tint = colors[button] or "#ffffff"

-- Hold drawing uses the texture's unzoomed size, so the body art is tagged
-- down to 32px to match pop'n column spacing.
local t = Def.Sprite {
	Texture = NOTESKIN:GetPath("", "_holdbody"),
	InitCommand = function(self)
		self:diffuse(color(tint))
	end,
}
return t

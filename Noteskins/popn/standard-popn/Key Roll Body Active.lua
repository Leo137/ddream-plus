local button = Var "Button"
local tint = colors[button] or "#ffffff"

local t = Def.Sprite {
	Texture = NOTESKIN:GetPath("", "_rollbody"),
	InitCommand = function(self)
		self:diffuse(color(tint))
	end,
}
return t

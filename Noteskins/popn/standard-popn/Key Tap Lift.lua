local button = Var "Button"
local tint = colors[button] or "#ffffff"

local t = Def.ActorFrame {
	Def.Sprite {
		Texture = NOTESKIN:GetPath("", "_lift"),
		InitCommand = function(self)
			self:diffuse(color(tint)):basezoom(0.5)
		end,
	},
	Def.Sprite {
		Texture = NOTESKIN:GetPath("", "_cross"),
		InitCommand = function(self)
			self:basezoom(0.5)
		end,
	},
}
return t

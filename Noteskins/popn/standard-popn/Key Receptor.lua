local button = Var "Button"
local tint = colors[button] or "#ffffff"

local t = Def.ActorFrame {
	Def.Sprite {
		Texture = NOTESKIN:GetPath("", "_receptor"),
		InitCommand = function(self)
			self:diffuse(color(tint)):basezoom(0.5)
		end,
	},
	Def.Sprite {
		Texture = NOTESKIN:GetPath("", "_rim"),
		InitCommand = function(self)
			self:basezoom(0.5)
		end,
	},
	Def.Sprite {
		Texture = NOTESKIN:GetPath("", "_flash"),
		InitCommand = function(self)
			self:diffuse(color(tint)):diffusealpha(0):basezoom(0.5)
		end,
		PressCommand = function(self)
			self:diffusealpha(0.45)
		end,
		LiftCommand = function(self)
			self:linear(0.15):diffusealpha(0)
		end,
	},
}
return t

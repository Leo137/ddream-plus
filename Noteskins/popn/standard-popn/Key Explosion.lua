local button = Var "Button"
local tint = colors[button] or "#ffffff"

local t = Def.ActorFrame {
	Def.Sprite {
		Texture = NOTESKIN:GetPath("", "_glow"),
		InitCommand = function(self)
			self:diffuse(color(tint)):diffusealpha(0):basezoom(0.5):zoom(1)
		end,
		W5Command = function(self)
			self:finishtweening():diffusealpha(0.7):zoom(1):linear(0.12):diffusealpha(0):zoom(1.15)
		end,
		W4Command = function(self)
			self:finishtweening():diffusealpha(0.8):zoom(1):linear(0.12):diffusealpha(0):zoom(1.15)
		end,
		W3Command = function(self)
			self:finishtweening():diffusealpha(0.85):zoom(1):linear(0.12):diffusealpha(0):zoom(1.18)
		end,
		W2Command = function(self)
			self:finishtweening():diffusealpha(0.9):zoom(1):linear(0.12):diffusealpha(0):zoom(1.2)
		end,
		W1Command = function(self)
			self:finishtweening():diffusealpha(1):zoom(1):linear(0.12):diffusealpha(0):zoom(1.22)
		end,
		HeldCommand = function(self)
			self:finishtweening():diffusealpha(0.55):zoom(1.05):linear(0.12):diffusealpha(0)
		end,
	},
}
return t

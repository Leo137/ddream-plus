local button = Var "Button"
local tint = colors[button] or "#ffffff"

-- Pop'n columns are 32px apart. These 128px doubleres sprites are 64px,
-- so they have to draw at half size or neighboring lanes overlap.
local t = Def.ActorFrame {
	Def.Sprite {
		Texture = NOTESKIN:GetPath("", "_note"),
		InitCommand = function(self)
			self:diffuse(color(tint)):basezoom(0.5)
		end,
	},
	Def.Sprite {
		Texture = NOTESKIN:GetPath("", "_shine"),
		InitCommand = function(self)
			self:basezoom(0.5)
		end,
	},
}
return t

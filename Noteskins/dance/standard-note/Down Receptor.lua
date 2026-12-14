-- Cardinal receptors are hudarrow.png, which points down.
-- Diagonal receptors are s_hudarrow.png, which points up-left.
-- The press glow is a solid white arrow. The editor draws every sprite
-- in this actor, so the glow is omitted and the gray receptor stays visible.
local button = Var "Button"
local spec = {
	Left = { arrow = "receptor-hudarrow", rot = 90 },
	Down = { arrow = "receptor-hudarrow", rot = 0 },
	Up = { arrow = "receptor-hudarrow", rot = 180 },
	Right = { arrow = "receptor-hudarrow", rot = -90 },
	UpLeft = { arrow = "receptor-s_hudarrow", rot = 0 },
	UpRight = { arrow = "receptor-s_hudarrow", rot = 90 },
}
local chosen = spec[button] or spec.Down

local t = Def.ActorFrame {
	Def.Sprite {
		Texture = NOTESKIN:GetPath("", chosen.arrow),
		BaseRotationZ = chosen.rot,
		Frame0000 = 0,
		Delay0000 = 0.1,
		Frame0001 = 1,
		Delay0001 = 0.1,
		Frame0002 = 2,
		Delay0002 = 0.4,
		Frame0003 = 3,
		Delay0003 = 0.4,
		InitCommand = function(self)
			self:effectclock("beat")
		end,
		NoneCommand = NOTESKIN:GetMetricA("ReceptorArrow", "NoneCommand"),
		PressCommand = NOTESKIN:GetMetricA("ReceptorArrow", "PressCommand"),
		LiftCommand = NOTESKIN:GetMetricA("ReceptorArrow", "LiftCommand"),
		W5Command = NOTESKIN:GetMetricA("ReceptorArrow", "W5Command"),
		W4Command = NOTESKIN:GetMetricA("ReceptorArrow", "W4Command"),
		W3Command = NOTESKIN:GetMetricA("ReceptorArrow", "W3Command"),
		W2Command = NOTESKIN:GetMetricA("ReceptorArrow", "W2Command"),
		W1Command = NOTESKIN:GetMetricA("ReceptorArrow", "W1Command"),
	},
}
return t

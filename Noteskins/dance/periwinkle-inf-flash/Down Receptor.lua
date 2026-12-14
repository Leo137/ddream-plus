--If a Command has "NOTESKIN:GetMetricA" in it, that means it gets the command from the metrics.ini, else use cmd(); to define command.
--If you dont know how "NOTESKIN:GetMetricA" works here is an explanation.
--NOTESKIN:GetMetricA("The [Group] in the metrics.ini", "The actual Command to fallback on in the metrics.ini");

local t =
	Def.ActorFrame {
	Def.Sprite {
		Texture = NOTESKIN:GetPath("_down", "Go Receptor"),
		Frame0000 = 0,
		Delay0000 = 0.2,
            InitCommand = function(self)
	self:effectclock("beat"):diffuseramp():effectcolor1(0.35,0.35,0.35,1):effectcolor2(0.85,0.85,0.85,1):effecttiming(0.5,0.5,0,0)
            end,
            PressCommand = function(self)
                self:visible(false)
            end,
            LiftCommand = function(self)
                self:visible(true)
            end,	
		NoneCommand = NOTESKIN:GetMetricA("ReceptorArrow", "NoneCommand"),
		W5Command = NOTESKIN:GetMetricA("ReceptorArrow", "W5Command"),
		W4Command = NOTESKIN:GetMetricA("ReceptorArrow", "W4Command"),
		W3Command = NOTESKIN:GetMetricA("ReceptorArrow", "W3Command"),
		W2Command = NOTESKIN:GetMetricA("ReceptorArrow", "W2Command"),
		W1Command = NOTESKIN:GetMetricA("ReceptorArrow", "W1Command")
	};

	Def.Sprite {
		Texture = NOTESKIN:GetPath("_down", "Go Receptor"),
		Frame0000 = 0,
		Delay0000 = 0.2,
            InitCommand = function(self)
                self:effectclock('beat')
                self:visible(false)
            end,
            PressCommand = function(self)
                self:visible(true)
            end,
            LiftCommand = function(self)
                self:visible(false)
            end,
		NoneCommand = NOTESKIN:GetMetricA("ReceptorArrow", "NoneCommand"),
		W5Command = NOTESKIN:GetMetricA("ReceptorArrow", "W5Command"),
		W4Command = NOTESKIN:GetMetricA("ReceptorArrow", "W4Command"),
		W3Command = NOTESKIN:GetMetricA("ReceptorArrow", "W3Command"),
		W2Command = NOTESKIN:GetMetricA("ReceptorArrow", "W2Command"),
		W1Command = NOTESKIN:GetMetricA("ReceptorArrow", "W1Command")
	}

}

return t

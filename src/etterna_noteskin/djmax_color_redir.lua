-- Button colors for DJMax skins that ship the parts without a loader.
local Nskin = ... or {}
Nskin.ButtonRedir = {
	Left = "White",
	Right = "White",
	Down = "Blue",
	Up = "Blue",
	UpLeft = "Blue",
	UpRight = "Blue",
	Key1 = "White",
	Key2 = "Blue",
	Key3 = "White",
	Key4 = "Red",
	Key5 = "White",
	Key6 = "Blue",
	Key7 = "White",
}
Nskin.Redir = function(sButton, sElement)
	if sElement == "Tap Fake" then
		sElement = "Tap Note"
	end
	if sElement == "Hold Body Inactive" or sElement == "Hold Body Active" then
		sElement = "Hold Body"
	end
	if sElement == "Hold Topcap Inactive" or sElement == "Hold Topcap Active" then
		sElement = "Hold Topcap"
	end
	if sElement == "Hold Bottomcap Inactive" or sElement == "Hold Bottomcap Active" then
		sElement = "Hold Bottomcap"
	end
	if sElement == "Roll Body Inactive" or sElement == "Roll Body Active" then
		sElement = "Roll Body"
	end
	if sElement == "Roll Topcap Inactive" or sElement == "Roll Topcap Active" then
		sElement = "Roll Topcap"
	end
	if sElement == "Roll Bottomcap Inactive" or sElement == "Roll Bottomcap Active" then
		sElement = "Roll Bottomcap"
	end
	if __steps_type == "StepsType_Dance_Solo" and (sButton == "Up" or sButton == "Down") then
		sButton = "Left"
	end
	sButton = Nskin.ButtonRedir[sButton] or sButton
	return sButton, sElement
end
-- These notes are not directional, and the caps are real sprites.
Nskin.PartsToRotate = {}
Nskin.Rotate = {}
Nskin.Blank = {
	["Hold Head Active"] = true,
	["Hold Head Inactive"] = true,
	["Hold Tail Active"] = true,
	["Hold Tail Inactive"] = true,
	["Roll Head Active"] = true,
	["Roll Head Inactive"] = true,
	["Roll Tail Active"] = true,
	["Roll Tail Inactive"] = true,
	["Tap Explosion Dim"] = true,
	["Tap Sparkle"] = true,
	["Tap Explosion Bright"] = true,
}
return Nskin

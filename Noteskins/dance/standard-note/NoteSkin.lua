-- DDream Studio dance/standard solo graphics, arranged as an Etterna noteskin.
-- The s_ arrow art points up-left, not down, so these angles differ from the
-- usual down-arrow noteskin. Cardinal freeze tails come from freezetail.png
-- in Left, Down, Up, Right order.

local Skin = {}

Skin.ButtonRedir = {
	Up = "Down",
	Down = "Down",
	Left = "Down",
	Right = "Down",
	UpLeft = "Down",
	UpRight = "Down",
}

-- Cells of freezetail.png: Left, Down, Up, Right.
Skin.FreezeTailFrame = {
	Left = 0,
	Down = 1,
	Up = 2,
	Right = 3,
	UpLeft = 0,
	UpRight = 3,
}

Skin.Rotate = {
	Left = -45,
	UpLeft = 0,
	Down = 225,
	Up = 45,
	UpRight = 90,
	Right = 135,
}

Skin.ElementRedir = {
	["Tap Fake"] = "Tap Note",
	["Hold Head Active"] = "Tap Note",
	["Hold Head Inactive"] = "Tap Note",
	["Roll Head Active"] = "Tap Note",
	["Roll Head Inactive"] = "Tap Note",
	["Hold Body Inactive"] = "Hold Body Active",
	["Roll Body Inactive"] = "Roll Body Active",
	["Hold Bottomcap Inactive"] = "Hold Bottomcap Active",
	["Roll Bottomcap Inactive"] = "Roll Bottomcap Active",
	["Roll Topcap Inactive"] = "Roll Topcap Active",
	["Roll Explosion"] = "Hold Explosion",
	["Tap Explosion Bright"] = "Glow",
	["Tap Explosion Dim"] = "Glow",
	["Hold Explosion"] = "Glow",
}

-- Receptors are oriented in Down Receptor.lua. Cardinals come from
-- hudarrow.png (points down) and diagonals from s_hudarrow.png (points
-- up-left), so they do not share the tap rotation table.
-- Lifts are an X. The arrow angles turn the cardinal columns into plus signs.
Skin.PartsToRotate = {
	["Tap Note"] = true,
	["Tap Fake"] = true,
	["Tap Explosion Bright"] = true,
	["Tap Explosion Dim"] = true,
	["Glow"] = true,
	["Hold Head Active"] = true,
	["Hold Head Inactive"] = true,
	["Roll Head Active"] = true,
	["Roll Head Inactive"] = true,
	["Hold Explosion"] = true,
	["Roll Explosion"] = true,
}

-- Roll art is vertical: an up-pointing cap, a zigzag body, and a pointed tail.
-- The arrow at the start is still the tap note.
Skin.RollPart = {
	["Roll Body Active"] = "rollbody",
	["Roll Topcap Active"] = "rollhead",
	["Roll Bottomcap Active"] = "rolltail",
	["Roll Tail Active"] = "rolltail",
}

Skin.Blank = {
	["Hold Topcap Active"] = true,
	["Hold Topcap Inactive"] = true,
	["Hold Tail Active"] = true,
	["Hold Tail Inactive"] = true,
	["Roll Tail Inactive"] = true,
}

function Skin.Load()
	local sButton = Var "Button"
	local sElement = Var "Element"
	local Element = Skin.ElementRedir[sElement] or sElement

	if Skin.Blank[sElement] or Skin.Blank[Element] then
		if Var "SpriteOnly" then
			return LoadActor(NOTESKIN:GetPath("", "_blank"))
		end
		return Def.Actor {}
	end

	local rollPart = Skin.RollPart[Element]
	if rollPart then
		return LoadActor(NOTESKIN:GetPath("", rollPart))
	end

	if Element == "Hold Bottomcap Active" then
		local frame = Skin.FreezeTailFrame[sButton] or 1
		-- Four entries make the 256x64 strip a 4-wide sheet. Length 0 keeps
		-- the sprite on Frame0000, which is that column's tail.
		return Def.Sprite {
			Texture = NOTESKIN:GetPath("", "solo-freezetail"),
			Frame0000 = frame,
			Delay0000 = 1,
			Frame0001 = 0,
			Delay0001 = 1,
			Frame0002 = 1,
			Delay0002 = 1,
			Frame0003 = 2,
			Delay0003 = 1,
		}
	end

	local Button = Skin.ButtonRedir[sButton] or sButton

	local t = LoadActor(NOTESKIN:GetPath(Button, Element))
	if Skin.PartsToRotate[Element] or Skin.PartsToRotate[sElement] then
		t.BaseRotationZ = Skin.Rotate[sButton] or 0
	end
	if sElement == "Explosion" or Element == "Explosion" then
		t.BaseRotationZ = nil
	end
	return t
end

return Skin

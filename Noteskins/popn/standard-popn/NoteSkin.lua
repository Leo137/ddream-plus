-- Arcade-style pop'n notes and receptors for DDReam Plus.
-- Lane covers are omitted on purpose. Every button shares the Key art and
-- tints it from this table.

colors = {
	["Left White"] = "#f4f4f4",
	["Left Yellow"] = "#ffe033",
	["Left Green"] = "#2ec42e",
	["Left Blue"] = "#3060ff",
	["Red"] = "#e82424",
	["Right Blue"] = "#3060ff",
	["Right Green"] = "#2ec42e",
	["Right Yellow"] = "#ffe033",
	["Right White"] = "#f4f4f4",
}

local ret = ... or {}

local OldRedir = ret.Redir

ret.Redir = function(sButton, sElement)
	sButton, sElement = OldRedir(sButton, sElement)

	if string.find(sElement, "Head") or sElement == "Tap Fake" then
		sElement = "Tap Note"
	end

	if string.find(sElement, "Inactive") then
		sElement = string.gsub(sElement, "Inactive", "Active")
	end

	sButton = "Key"
	return sButton, sElement
end

ret.Blank = {
	["Hold Explosion"] = true,
	["Roll Explosion"] = true,
	["Hold Topcap Active"] = true,
	["Hold Topcap Inactive"] = true,
	["Roll Topcap Active"] = true,
	["Roll Topcap Inactive"] = true,
	["Hold Tail Active"] = true,
	["Hold Tail Inactive"] = true,
	["Roll Tail Active"] = true,
	["Roll Tail Inactive"] = true,
}

return ret

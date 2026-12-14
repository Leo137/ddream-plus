-- Hold heads use the `_down hold active` doubleres strip (1 column × 8 color rows).
local texture = NOTESKIN:GetPath("_down", "hold active")
if string.find(Var "Element", "Active") then
	return Def.Sprite {
		Texture = texture,
		Frame0000 = 0,
		Delay0000 = 1,
	}
end
return Def.Sprite {
	Texture = texture,
	Frame0000 = 0,
	Delay0000 = 1,
}

local t =
	Def.ActorFrame {
	Def.Sprite {
		Texture = NOTESKIN:GetPath("_Down", "Tap Mine");
		Frame0000 = 0;
		Delay0000 = 1;
		InitCommand=function(self)
			self:effectclock("timer"):diffuseshift():effectcolor1(color("1,1,1,1")):effectcolor2(color("0.5451,0.61176,1,1")):effectperiod(1)
		end;

	};
}
return t

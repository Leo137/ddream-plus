local t = Def.ActorFrame {
	NOTESKIN:LoadActor( Var "Button", "Hold Explosion" ) .. {
		HoldingOnCommand=NOTESKIN:GetMetricA("HoldGhostArrow", "HoldingOnCommand");
		HoldingOffCommand=NOTESKIN:GetMetricA("HoldGhostArrow", "HoldingOffCommand");
		InitCommand=function(self)
			self:playcommand("HoldingOff"):finishtweening()
		end;
	};

	NOTESKIN:LoadActor( Var "Button", "Roll Explosion" ) .. {
		RollOnCommand=NOTESKIN:GetMetricA("HoldGhostArrow", "RollOnCommand");
		RollOffCommand=NOTESKIN:GetMetricA("HoldGhostArrow", "RollOffCommand");
		InitCommand=function(self)
			self:playcommand("RollOff"):finishtweening()
		end;
	};
	
	Def.ActorFrame {
		NOTESKIN:LoadActor( Var "Button", "Tap Explosion Spark" ) .. {
			InitCommand=function(self)
				self:diffusealpha(0)
			end;
			W1Command=NOTESKIN:GetMetricA("Spark", "W1Command"); 
			W2Command=NOTESKIN:GetMetricA("Spark", "W2Command"); 
			W3Command=NOTESKIN:GetMetricA("Spark", "W3Command"); 
			JudgmentCommand=function(self)
				self:finishtweening()
			end;
			BrightCommand=function(self)
				self:visible(true)
			end;
			DimCommand=function(self)
				self:visible(true)
			end;
		};
	};	
	
	Def.ActorFrame {
		NOTESKIN:LoadActor( Var "Button", "Tap Star" ) .. {
			InitCommand=function(self)
				self:diffusealpha(0):finishtweening()
			end;
			W1Command=NOTESKIN:GetMetricA("Particle", "W1Command");
			W2Command=NOTESKIN:GetMetricA("Particle", "W2Command");
			W3Command=NOTESKIN:GetMetricA("Particle", "W3Command");
			W4Command=NOTESKIN:GetMetricA("Particle", "W4Command");
			W5Command=NOTESKIN:GetMetricA("Particle", "W5Command");
			JudgmentCommand=function(self)
				self:finishtweening():rotationz(math.random() * 360)
			end;
			BrightCommand=function(self)
				self:visible(true)
			end;
			DimCommand=function(self)
				self:visible(true)
			end;
		};	
	};	

		NOTESKIN:LoadActor( Var "Button", "Tap Explosion Dim" ) .. {
			InitCommand=function(self)
				self:diffusealpha(0)
			end;
			W1Command=NOTESKIN:GetMetricA("GhostArrowDim", "W1Command");
			W2Command=NOTESKIN:GetMetricA("GhostArrowDim", "W2Command");
			W3Command=NOTESKIN:GetMetricA("GhostArrowDim", "W3Command");
			W4Command=NOTESKIN:GetMetricA("GhostArrowDim", "W4Command");
			W5Command=NOTESKIN:GetMetricA("GhostArrowDim", "W5Command");
			JudgmentCommand=function(self)
				self:finishtweening()
			end;
			BrightCommand=function(self)
				self:visible(true)
			end;
			DimCommand=function(self)
				self:visible(true)
			end;
		};
		
		NOTESKIN:LoadActor( Var "Button", "HitMine Explosion" ) .. {
			InitCommand=function(self)
				self:blend("BlendMode_Add"):diffusealpha(0)
			end;
			HitMineCommand=NOTESKIN:GetMetricA("GhostArrowBright", "HitMineCommand");
		};
}
return t;
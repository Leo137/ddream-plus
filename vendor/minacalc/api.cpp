#define STANDALONE_CALC

#include "api.h"
#include "MinaCalc/MinaCalc.h"

#include <vector>

// Same constant as MinaCalcHelpers.h; avoid pulling that header into this
// translation unit (it relies on Etterna's math includes).
static constexpr float k_default_score_goal = 0.93F;

extern "C" int
minacalc_version(void)
{
	return GetCalcVersion();
}

extern "C" MinaSkillsets
minacalc_msd(const MinaNote *rows,
			 size_t num_rows,
			 float music_rate,
			 unsigned int keycount)
{
	MinaSkillsets out{};
	if (rows == nullptr || num_rows <= 1) {
		return out;
	}

	std::vector<NoteInfo> notes;
	notes.reserve(num_rows);
	for (size_t i = 0; i < num_rows; ++i) {
		notes.push_back(NoteInfo{ rows[i].notes, rows[i].row_time });
	}

	Calc calc;
	calc.ssr = false;
	calc.debugmode = false;
	calc.keycount = keycount;

	const auto values = calc.CalcMain(notes, music_rate, k_default_score_goal);
	if (values.size() >= NUM_Skillset) {
		out.overall = values[Skill_Overall];
		out.stream = values[Skill_Stream];
		out.jumpstream = values[Skill_Jumpstream];
		out.handstream = values[Skill_Handstream];
		out.stamina = values[Skill_Stamina];
		out.jackspeed = values[Skill_JackSpeed];
		out.chordjack = values[Skill_Chordjack];
		out.technical = values[Skill_Technical];
	}
	return out;
}

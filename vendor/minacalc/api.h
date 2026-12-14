#pragma once

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct MinaNote {
	unsigned int notes;
	float row_time;
} MinaNote;

typedef struct MinaSkillsets {
	float overall;
	float stream;
	float jumpstream;
	float handstream;
	float stamina;
	float jackspeed;
	float chordjack;
	float technical;
} MinaSkillsets;

int minacalc_version(void);

/* File MSD at `music_rate` (usually 1.0). Matches Etterna song-select cache. */
MinaSkillsets minacalc_msd(const MinaNote *rows,
						   size_t num_rows,
						   float music_rate,
						   unsigned int keycount);

#ifdef __cplusplus
}
#endif

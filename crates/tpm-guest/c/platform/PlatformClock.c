//** Introduction
//
// The TPM's clock.
//
// The TPM wants milliseconds that start at zero when it is powered on, never go
// backwards and are never stopped. The platform's counter gives that, as the
// processor's time-stamp counter does for as long as the machine is up. The
// platform's rate is adjustable, within the tolerance a TPM clock has, by the
// TPM2_ClockRateAdjust command.

#include <immintrin.h>

#include "Tpm.h"

#include "PlatformInternal.h"

// CLOCK_NOMINAL is the number of counts a clock tick takes at the nominal rate.
// The adjustments change that number, and the clock follows: a larger number
// makes the clock slower. The scale is that of the reference platform's, in
// which a count is a thirtieth of a microsecond.
#define CLOCK_NOMINAL 30000
// A 1% change in rate is 300 counts
#define CLOCK_ADJUST_COARSE 300
// A 0.1% change in rate is 30 counts
#define CLOCK_ADJUST_MEDIUM 30
// A minimum change in rate is 1 count
#define CLOCK_ADJUST_FINE 1
// The clock tolerance is +/-15% (4500 counts)
// Allow some guard band (16.7%)
#define CLOCK_ADJUST_LIMIT 5000

static uint64_t s_startTicks;
// The time on the platform's clock when the TPM's clock was last brought up to
// date, and the time on the TPM's clock then, both in milliseconds.
static uint64_t     s_realPrevious;
static uint64_t     s_tpmTime;
static unsigned int s_adjustRate = CLOCK_NOMINAL;
static int          s_timerReset;
static int          s_timerStopped;

// The platform's counter, in counts.
static uint64_t Ticks(void)
{
    return PlatformSources.ticks != NULL ? PlatformSources.ticks() : __rdtsc();
}

// The platform's time since it was last reset, in milliseconds. The whole
// seconds and the part of a second are converted apart, so that neither product
// can overflow however long the machine has been up.
static uint64_t Milliseconds(void)
{
    uint64_t ticks = Ticks() - s_startTicks;
    uint64_t rate  = PlatformSources.ticksPerSecond;
    //
    if(rate == 0)
        return 0;
    return (ticks / rate) * 1000 + (ticks % rate) * 1000 / rate;
}

//*** PlatformClockReset()
// Starts the clock at zero, as a power cycle does.
void PlatformClockReset(void)
{
    s_startTicks   = Ticks();
    s_realPrevious = 0;
    s_tpmTime      = 0;
    s_adjustRate   = CLOCK_NOMINAL;
    s_timerReset   = TRUE;
    s_timerStopped = TRUE;
}

//***_plat__TimerRead()
// This function provides access to the tick timer of the platform. The TPM code
// uses this value to drive the TPM Clock.
LIB_EXPORT uint64_t _plat__TimerRead(void)
{
    uint64_t now = Milliseconds();
    //
    if(now > s_realPrevious)
    {
        // The time that has passed on the platform's clock is passed on the
        // TPM's at the rate it is adjusted to. The part of it that the division
        // does not account for is left for the next time.
        uint64_t elapsed  = now - s_realPrevious;
        uint64_t adjusted = elapsed * CLOCK_NOMINAL / s_adjustRate;
        //
        s_tpmTime += adjusted;
        s_realPrevious += adjusted * s_adjustRate / CLOCK_NOMINAL;
    }
    return s_tpmTime;
}

//*** _plat__TimerWasReset()
// This function is used to interrogate the flag indicating if the tick timer has
// been reset. It clears the flag.
LIB_EXPORT int _plat__TimerWasReset(void)
{
    int retVal   = s_timerReset;
    s_timerReset = FALSE;
    return retVal;
}

//*** _plat__TimerWasStopped()
// This function is used to interrogate the flag indicating if the tick timer has
// been stopped. It clears the flag.
LIB_EXPORT int _plat__TimerWasStopped(void)
{
    int retVal     = s_timerStopped;
    s_timerStopped = FALSE;
    return retVal;
}

//***_plat__ClockRateAdjust()
// Adjust the clock rate
LIB_EXPORT void _plat__ClockRateAdjust(_plat__ClockAdjustStep adjust)
{
    // Time up to now passes at the rate that was.
    _plat__TimerRead();
    switch(adjust)
    {
        // slower increases the divisor
        case PLAT_TPM_CLOCK_ADJUST_COARSE_SLOWER:
            s_adjustRate += CLOCK_ADJUST_COARSE;
            break;
        case PLAT_TPM_CLOCK_ADJUST_MEDIUM_SLOWER:
            s_adjustRate += CLOCK_ADJUST_MEDIUM;
            break;
        case PLAT_TPM_CLOCK_ADJUST_FINE_SLOWER:
            s_adjustRate += CLOCK_ADJUST_FINE;
            break;
        // faster decreases the divisor
        case PLAT_TPM_CLOCK_ADJUST_FINE_FASTER:
            s_adjustRate -= CLOCK_ADJUST_FINE;
            break;
        case PLAT_TPM_CLOCK_ADJUST_MEDIUM_FASTER:
            s_adjustRate -= CLOCK_ADJUST_MEDIUM;
            break;
        case PLAT_TPM_CLOCK_ADJUST_COARSE_FASTER:
            s_adjustRate -= CLOCK_ADJUST_COARSE;
            break;
    }
    if(s_adjustRate > CLOCK_NOMINAL + CLOCK_ADJUST_LIMIT)
        s_adjustRate = CLOCK_NOMINAL + CLOCK_ADJUST_LIMIT;
    if(s_adjustRate < CLOCK_NOMINAL - CLOCK_ADJUST_LIMIT)
        s_adjustRate = CLOCK_NOMINAL - CLOCK_ADJUST_LIMIT;
}

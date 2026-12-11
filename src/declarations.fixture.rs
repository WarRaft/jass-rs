// A few of the site's declarations, as `/api/declarations/all` gives them:
// the tests' base (`declarations::current` under test).
&[
    (r#"Sin"#, r#"native Sin takes real radians returns real"#, r#"<title>Sin</title>
<declaration>native Sin takes real radians returns real</declaration>
<lang>en</lang>
<tags>jass native</tags>
<author>jassdoc</author>

Takes a real value input in radians and returns its sine value. The domain of
the input is all real numbers and the range of the output is -1 to 1 inclusive.

> [!PARAM] radians
> The input radians.

> [!PURE]

> [!PATCH] Blizzard 1.00"#, r#"6b12ade44d36e3a5897e305d"#),
    (r#"KillUnit"#, r#"native KillUnit takes unit whichUnit returns nothing"#, r#"<title>KillUnit</title>
<declaration>native KillUnit takes unit whichUnit returns nothing</declaration>
<lang>en</lang>
<tags>jass native</tags>
<author>jassdoc</author>

> [!PATCH] Blizzard 1.00

> [!EFFECT] write"#, r#"6b12ae364d36e3a5897e335b"#),
    (r#"bj_DEGTORAD"#, r#"constant real bj_DEGTORAD = bj_PI/180.0"#, r#"<title>bj_DEGTORAD</title>
<declaration>constant real bj_DEGTORAD = bj_PI/180.0</declaration>
<lang>en</lang>
<tags>jass constant</tags>
<author>jassdoc</author>

> [!PATCH] Blizzard 1.00"#, r#"6b12b84a97a9948cdf5ab726"#),
    (r#"bj_lastCreatedUnit"#, r#"unit bj_lastCreatedUnit = null"#, r#"<title>bj_lastCreatedUnit</title>
<declaration>unit bj_lastCreatedUnit = null</declaration>
<lang>en</lang>
<tags>jass global</tags>
<author>jassdoc</author>

> [!PATCH] Blizzard 1.00"#, r#"6b12b8d797a9948cdf5abae1"#),
    (r#"CosBJ"#, r#"function CosBJ takes real degrees returns real"#, r#"<title>CosBJ</title>
<declaration>function CosBJ takes real degrees returns real</declaration>
<lang>en</lang>
<tags>jass native</tags>
<author>jassdoc</author>

> [!PATCH] Blizzard 1.00

```jass
function CosBJ takes real degrees returns real
    return Cos(degrees * bj_DEGTORAD)
endfunction
```"#, r#"6b12af7a4d36e3a5897e3eed"#),
    (r#"Cos"#, r#"native Cos takes real radians returns real"#, r#"<title>Cos</title>
<declaration>native Cos takes real radians returns real</declaration>
<lang>en</lang>
<tags>jass native</tags>
<author>jassdoc</author>

Takes a real value input in radians and returns its cosine value. The domain of
the input is all real numbers and the range of the output is -1 to 1 inclusive.

> [!PARAM] radians
> The input radians.

> [!PURE]

> [!PATCH] Blizzard 1.00"#, r#"6b12ade44d36e3a5897e305f"#),
    (r#"GetUnitState"#, r#"constant native GetUnitState takes unit whichUnit, unitstate whichUnitState returns real"#, r#"<title>GetUnitState</title>
<declaration>constant native GetUnitState takes unit whichUnit, unitstate whichUnitState returns real</declaration>
<lang>en</lang>
<tags>jass native</tags>
<author>jassdoc</author>

Returns unit's current unit state as an absolute value.

**Example:** Retrieve a unit's current/max HP and mana:

    call GetUnitState(myUnit, UNIT_STATE_MAX_MANA) // returns 285.0

> [!NOTE]
> See: `SetUnitState`.

> [!PATCH] Blizzard 1.00

> [!EFFECT] read"#, r#"6b12ae524d36e3a5897e344f"#),
    (r#"UNIT_STATE_LIFE"#, r#"constant unitstate UNIT_STATE_LIFE = ConvertUnitState(0)"#, r#"<title>UNIT_STATE_LIFE</title>
<declaration>constant unitstate UNIT_STATE_LIFE = ConvertUnitState(0)</declaration>
<lang>en</lang>
<tags>jass constant</tags>
<author>jassdoc</author>

> [!PATCH] Blizzard 1.00"#, r#"6b12b5d597a9948cdf5aa9e1"#),
    (r#"I2R"#, r#"native I2R takes integer i returns real"#, r#"<title>I2R</title>
<declaration>native I2R takes integer i returns real</declaration>
<lang>en</lang>
<tags>jass native</tags>
<author>jassdoc</author>

Returns a real representation for integer i.

Lua: If i is not an integer or i is null, raises an error.

> [!PURE]

> [!PATCH] Blizzard 1.00"#, r#"6b12ade64d36e3a5897e3071"#),
    (r#"SquareRoot"#, r#"native SquareRoot takes real x returns real"#, r#"<title>SquareRoot</title>
<declaration>native SquareRoot takes real x returns real</declaration>
<lang>en</lang>
<tags>jass native</tags>
<author>jassdoc</author>

Returns the square root of x.
If x is less than or equal to zero this returns 0.0

> [!PARAM] x
> Should be greater than or equal to 0.

> [!PURE]

> [!PATCH] Blizzard 1.00"#, r#"6b12ade54d36e3a5897e306b"#),
    (r#"R2S"#, r#"native R2S takes real r returns string"#, r#"<title>R2S</title>
<declaration>native R2S takes real r returns string</declaration>
<lang>en</lang>
<tags>jass native</tags>
<author>jassdoc</author>

Returns a string representation for real r with precision of 3 digits.
The real is correctly rounded to nearest to fit within the precision.

Lua: Raises an error if r is null.

**Example:**

`R2S(1.12) --> 1.120`{.lua}
Equivalent to: `R2SW(r, 0, 3)` and Lua: `string.format("%.3f", r)`{.lua}

> [!NOTE]
> See: `R2SW`.

> [!PURE]

> [!PATCH] Blizzard 1.00"#, r#"6b12ade74d36e3a5897e3077"#),
    (r#"BJDebugMsg"#, r#"function BJDebugMsg takes string msg returns nothing"#, r#"<title>BJDebugMsg</title>
<declaration>function BJDebugMsg takes string msg returns nothing</declaration>
<lang>en</lang>
<tags>jass native</tags>
<author>jassdoc</author>

> [!PATCH] Blizzard 1.00

```jass
function BJDebugMsg takes string msg returns nothing
    local integer i = 0
    loop
        call DisplayTimedTextToPlayer(Player(i),0,0,60,msg)
        set i = i + 1
        exitwhen i == bj_MAX_PLAYERS
    endloop
endfunction
```"#, r#"6b12af774d36e3a5897e3ed3"#),
    (r#"GetPlayers"#, r#"native GetPlayers takes nothing returns integer"#, r#"<title>GetPlayers</title>
<declaration>native GetPlayers takes nothing returns integer</declaration>
<lang>en</lang>
<tags>jass native</tags>
<author>jassdoc</author>

> [!PATCH] Blizzard 1.00

> [!EFFECT] read"#, r#"6b12aded4d36e3a5897e30b5"#),
    (r#"UnitAddAbility"#, r#"native UnitAddAbility takes unit whichUnit, integer abilityId returns boolean"#, r#"<title>UnitAddAbility</title>
<declaration>native UnitAddAbility takes unit whichUnit, integer abilityId returns boolean</declaration>
<lang>en</lang>
<tags>jass native</tags>
<author>jassdoc</author>

Adds the ability to target unit. Can be used to add an ability to any hero.
The added ability is level 1 and without a cooldown.

Returns:

- true if the addition was successful (hero did not have this ability before)
- false otherwise (hero already has this ability)

> [!PARAM] whichUnit
> Target unit.

> [!PARAM] abilityId
> Abilities' raw code identifier.

> [!PATCH] Blizzard 1.07

> [!EFFECT] write"#, r#"6b12ae5a4d36e3a5897e349f"#),
]

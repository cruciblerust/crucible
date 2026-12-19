<?php

declare(strict_types=1);
/*
 * This file is part of Crucible.
 *
 * Copyright (c) 2026 Luciano Federico Pereira
 * Licensed under the MIT License.
 */

namespace Crucible2\Runner\PHPStan\Coverage;

/**
 * What a data source can vouch for. Off is the one state a rule is silent in:
 * the configuration turned it off, or no Crucible is installed for `auto` to
 * find. Every other state that is not Ready is reported (CrucibleDataRule).
 */
enum Status
{
    case Off;
    case Missing;
    case Unreadable;
    case Ready;
}

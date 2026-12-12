<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Exception;

/** A test that stopped itself: the outcome is `skip`. */
final class Skipped extends Exception {}

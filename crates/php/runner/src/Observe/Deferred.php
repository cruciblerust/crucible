<?php

declare(strict_types=1);

namespace Crucible2\Runner\Observe;

use Exception;

/** A check that would load a class, put off until the tests are over (Observer). */
final class Deferred extends Exception {}

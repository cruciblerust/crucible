<?php

declare(strict_types=1);

namespace Fixture\Modules\Wiki\Handlers;

use Fixture\Modules\Wiki\Page;

final class Show
{
    public function __invoke(): Page
    {
        return new Page();
    }
}

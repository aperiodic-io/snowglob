import os
from urllib.parse import unquote, urlsplit

SECRET_KEY = "example"
INSTALLED_APPS = ["django.contrib.contenttypes", "django.contrib.auth", "shop"]
DEFAULT_AUTO_FIELD = "django.db.models.BigAutoField"
USE_TZ = True

_url = urlsplit(os.environ.get("DATABASE_URL", "postgresql://localhost/shop"))  # or dj_database_url, django-environ
DATABASES = {"default": {
    "ENGINE": "django.db.backends.postgresql", "NAME": unquote(_url.path[1:]), "HOST": _url.hostname, "PORT": _url.port or "",
    "USER": unquote(_url.username or ""), "PASSWORD": unquote(_url.password or ""),
}}

TEST_RUNNER = "snowglob_testkit.django.ForkRunner"  # only for `manage.py test`

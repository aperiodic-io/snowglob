from django.urls import path

from . import views

urlpatterns = [path("summary", views.summary), path("top", views.top), path("hit", views.hit), path("ready", views.ready)]
